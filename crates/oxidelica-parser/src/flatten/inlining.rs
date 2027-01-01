//! Inlining a call: the body run in place of it, what it answers
//! with put where the call stood, and what it came to remembered for
//! the next asking.
//!
//! Carved out of `algorithms` unchanged.

use super::carried::walkable;
use super::shapes::*;
use super::*;
use std::cell::RefCell;

/// A call nothing could inline, left standing for the run to walk: under
/// the name of a copy of its own where the medium it was asked under
/// changes what the body reads, and under the name that wrote it
/// otherwise. Refused, naming the constant, where a body it calls would
/// still read its base's value over the medium's.
pub(super) fn left_standing(
    class: &ClassDef,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
) -> Result<Expr, String> {
    let carried = super::carried::carried_under_mark(class, registry);
    if let Some(why) = super::arrays::constant_the_walk_misreads(class, registry, carried.is_some())
    {
        return Err(why);
    }
    Ok(Expr::Call(
        carried.unwrap_or_else(|| class.name.clone()),
        args.to_vec(),
    ))
}

/// The call a tuple leaves to the walk: of the body as the package it was
/// asked through has it, as [`left_standing`] leaves one of an expression.
pub(super) fn standing_for_a_tuple(
    class: &ClassDef,
    arguments: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
) -> Result<Expr, String> {
    match tuples_past_their_package() {
        true => Ok(Expr::Call(class.name.clone(), arguments.to_vec())),
        false => {
            let standing = left_standing(class, arguments, registry)?;
            // A list it is handed goes to the walk whole.
            if let Expr::Call(called, _) = &standing {
                super::names::stands_for_the_run(called, scope);
            }
            Ok(standing)
        }
    }
}

/// Whether a tuple reads the values of the package behind the one it names:
/// `OXIDELICA_TUPLES_PAST_THEIR_PACKAGE=1`.
fn tuples_past_their_package() -> bool {
    static PAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PAST.get_or_init(|| std::env::var_os("OXIDELICA_TUPLES_PAST_THEIR_PACKAGE").is_some())
}

/// What a tuple takes from a body that leaves an output unset on some road:
/// the answers of the walk, which knows the road. `why` is what writing the
/// body out came to, and stays the answer where the run cannot carry it.
pub(super) fn outputs_of_the_road_taken(
    why: String,
    class: &ClassDef,
    arguments: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
) -> Result<Vec<(String, Expr)>, String> {
    if !left_unset(&why) || walkable(class, registry).is_err() || !carried_by_the_run(arguments) {
        return Err(why);
    }
    let standing = standing_for_a_tuple(class, arguments, registry, scope)?;
    Ok(walked_outputs(class, registry, &standing))
}

/// Whether a call is `class` left standing, under its own name or under
/// the name of a copy [`left_standing`] carried it as.
pub(super) fn stands_for(called: &str, class: &ClassDef) -> bool {
    called == class.name
        || super::carried::carried_pair(called).is_some_and(|(body, _)| body == class.name)
}

/// Inline a function call: arguments are bound to the inputs, the
/// algorithm's assignments are substituted in order, and the output
/// expression replaces the call.
/// Inline a call in an expression: the value is the first output. A
/// function with several outputs may still be called this way; the
/// rest are computed for nothing and dropped, as the spec allows.
pub(super) fn inline_function(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
) -> Result<Expr, String> {
    // A call nothing can inline is left standing, and the run walks the
    // body for itself. Two things cannot be inlined: a loop whose trip
    // count the model decides rather than the compiler, and a
    // recursion that does not come to an end here.
    //
    // Neither is known by looking. A function that leads back to
    // itself unrolls perfectly well when what decides the recursion is
    // settled - the standard library builds an m-phase winding by
    // halving m until it is odd, and with m a parameter every step of
    // that is decidable. So the unrolling is tried, and the depth
    // guard inside is what says it will not come to an end.
    // A body is inlined into a body into a body: the media library
    // asks a property of a property of a state, and each step starts
    // its own count. What is nested this deep did not come to an end
    // by inlining, so the call is left standing and the run walks it.
    if algorithms::INLINING.with(|deep| deep.get()) > algorithms::MAX_NESTED_CALLS {
        return left_standing(class, args, registry);
    }
    let _nested = algorithms::Nested::deeper();
    // A call left standing is walked under the name of the class that
    // wrote it, unless the medium it was asked under changes what the
    // body reads - then under a copy of its own, prepared under that
    // medium. What the bodies it calls would misread is refused here,
    // naming the constant.
    let standing = || left_standing(class, args, registry);
    // Where a body leads back to itself the unrolling is a try rather
    // than a demand: the walk is waiting behind it, so anything the
    // inliner will not do - a loop it cannot unroll, a shape it cannot
    // carry, a recursion with no bottom - means the call stands and
    // the run walks it. For a body that does not lead back to itself
    // there is nothing behind, and a refusal is a refusal.
    let speculative = recursive(class, registry);
    // A call that ends up standing was not inlined, so whatever checks
    // the attempt set aside are checks of a body nobody ran.
    let mark = checks_mark();
    let files = files::mark();
    let standing = || {
        checks_rewind(mark);
        files::lose_since(
            files.clone(),
            "a call that changes them was left to the run",
        );
        standing()
    };
    let attempt = inline_function_outputs(class, args, shapes, consts, registry, depth);
    let mut outputs = match attempt {
        Ok(outputs) => outputs,
        // A body that leaves by a `break` or a `return` the compiler
        // cannot decide is one it cannot write out at all: which
        // statements run is what the leaving decides. Walking it is
        // the answer, so the call stands - unless a walk could not
        // carry what the body takes or answers with, and then the
        // refusal is a refusal after all.
        Err(why)
            if why.starts_with(UNDECIDABLE_LOOP)
                || why.contains(NO_BOTTOM)
                || ((why.contains(UNDECIDABLE_LEAVING) || left_unset(&why))
                    && walkable(class, registry).is_ok()) =>
        {
            return standing()
        }
        Err(_) if speculative => return standing(),
        Err(why) => {
            checks_rewind(mark);
            return Err(why);
        }
    };
    // An unrolling that still holds a call of its own cycle did not
    // reach the bottom: it stopped where the compiler stopped
    // following, and what it left behind is the same call under a pile
    // of conditions. The call is better off standing.
    if outputs
        .iter()
        .any(|(_, value)| algorithms::holds_unbounded_call(value, registry))
    {
        return standing();
    }
    let value = outputs.remove(0).1;
    // What a function says about its own inverse is checked and then
    // set aside. The nonlinear corrector already solves `f(x) = u` for
    // `x` where an inverse would have said the answer outright, so
    // reaching for one would save work rather than make anything
    // possible - and an annotation nobody reads is still worth
    // refusing when it names something that is not there.
    check_inverse(class, registry)?;
    // A function that said how to differentiate itself is inlined for
    // its value like any other, and keeps its rule beside it - so a
    // body the differentiator could not read is still differentiable.
    match &class.derivative {
        None => Ok(value),
        // A `noDerivative` over an input that is a Real, or an array of
        // them, is a different claim from one over a record: the value
        // is a number with a rate of change, and the annotation says
        // the rule does not want it. Only the record case is read here
        // - the auxiliary the caller worked out - and the rest is left
        // where it was, with no rule, so that the refusal comes where
        // the derivative is asked for rather than from a rule nobody
        // has checked.
        Some(_)
            if class.derivative_unseeded.iter().any(|name| {
                function_components(registry, class, 0).iter().any(|c| {
                    c.name == *name
                        && c.causality == Causality::Input
                        && is_real(registry, c, &class.name, &class.imports)
                })
            }) =>
        {
            Ok(value)
        }
        // A rule over an auxiliary record is worth carrying only if it
        // comes out as one scalar expression. The rule body reads the
        // record field by field, and where the record is an array of
        // its own the rule is built holding an array - which is a
        // shape no later pass can put where a number belongs, and the
        // model is then refused for the rule rather than for anything
        // it says itself. Where that happens the value travels with no
        // rule at all, exactly as it did before the annotation was
        // read: the refusal, if one is owed, comes where the
        // derivative is asked for.
        Some(named) if !class.derivative_unseeded.is_empty() => {
            match derivative_rule(class, named, args, shapes, consts, registry, depth) {
                Ok(rule) if !holds_an_array(&rule.0) => Ok(Expr::WithDerivative(
                    std::sync::Arc::new(value),
                    std::sync::Arc::new(rule.0),
                    rule.1,
                )),
                _ => Ok(value),
            }
        }
        Some(named) => {
            let rule = derivative_rule(class, named, args, shapes, consts, registry, depth)?;
            Ok(Expr::WithDerivative(
                std::sync::Arc::new(value),
                std::sync::Arc::new(rule.0),
                rule.1,
            ))
        }
    }
}

/// Whether a rule came out holding a shape rather than a number.
///
/// Matched by name so that a variant added to `Expr` has to be decided
/// about here: what this asks is whether the whole expression can
/// stand where one number belongs, and a catch-all answering "yes"
/// would put an array there silently.
fn holds_an_array(expr: &Expr) -> bool {
    match expr {
        Expr::Array(_) | Expr::MatrixRows(_) | Expr::Range(..) | Expr::Comprehension(..) => true,
        Expr::Number(_)
        | Expr::Bool(_)
        | Expr::Str(_)
        | Expr::Ref(_)
        | Expr::Time
        | Expr::ColonSubscript
        | Expr::EndSubscript => false,
        Expr::Neg(inner) | Expr::Not(inner) => holds_an_array(inner),
        Expr::Bin(_, a, b) | Expr::Rel(_, a, b) | Expr::And(a, b) | Expr::Or(a, b) => {
            holds_an_array(a) || holds_an_array(b)
        }
        Expr::If(c, a, b) => holds_an_array(c) || holds_an_array(a) || holds_an_array(b),
        Expr::Index(base, subs) => holds_an_array(base) || subs.iter().any(holds_an_array),
        Expr::Member(base, _) => holds_an_array(base),
        Expr::Call(_, args) => args.iter().any(holds_an_array),
        Expr::Elementwise(_, a, b) => holds_an_array(a) || holds_an_array(b),
        Expr::NamedArg(_, inner) => holds_an_array(inner),
        Expr::WithDerivative(value, rule, seeds) => {
            holds_an_array(value)
                || holds_an_array(rule)
                || seeds.iter().any(|(_, seed)| holds_an_array(seed))
        }
        Expr::Tuple(parts) => parts.iter().flatten().any(holds_an_array),
    }
}

/// Check what a function says about its own inverse: the function it
/// names has to be there, the input it claims to solve for has to be
/// one of its own, and what it hands the inverse has to be something it
/// has to hand.
fn check_inverse(class: &ClassDef, registry: &HashMap<&str, &ClassDef>) -> Result<(), String> {
    let named = |wanted: &str, causality: Causality| {
        class
            .components
            .iter()
            .any(|component| component.name == wanted && component.causality == causality)
    };
    for (solved_for, called, arguments) in &class.inverse {
        if lookup(registry, called, &class.name, &class.imports).is_none() {
            return Err(format!(
                "`{}` says `{called}` inverts it, and there is no such function",
                class.name
            ));
        }
        if !named(solved_for, Causality::Input) {
            return Err(format!(
                "`{}` says its inverse solves for `{solved_for}`, which is not one of its \
                 inputs",
                class.name
            ));
        }
        for argument in arguments {
            if !named(argument, Causality::Input) && !named(argument, Causality::Output) {
                return Err(format!(
                    "the inverse of `{}` is handed `{argument}`, which `{}` neither takes \
                     nor gives",
                    class.name, class.name
                ));
            }
        }
    }
    Ok(())
}

/// Inline the function a `derivative` annotation names, leaving a name
/// where each argument's own derivative belongs.
///
/// The derivative function takes what the original takes and then one
/// more for each of those, in the same order - so the second half of
/// its inputs is what the rule is a rule about.
fn derivative_rule(
    class: &ClassDef,
    named: &str,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
) -> Result<(Expr, Vec<(String, Expr)>), String> {
    let of = lookup(registry, named, &class.name, &class.imports).ok_or_else(|| {
        format!(
            "`{}` says its derivative is `{named}`, and there is no such function",
            class.name
        )
    })?;
    // What a function takes may be written in a base of it:
    // `redeclare function extends saturationPressure` says only what
    // the body is, and the base says what goes in. Counting a class's
    // own declarations alone makes such a function take nothing, and
    // its derivative is then refused for taking too much.
    let inputs = |class: &ClassDef| {
        function_components(registry, class, 0)
            .iter()
            .filter(|component| component.causality == Causality::Input)
            .count()
    };
    // Only what can be differentiated gets a derivative handed to it.
    // A table is asked for a value by `(tableID, column, u)`, and
    // neither the table nor the column has a rate of change: the
    // derivative function takes the three and then `der_u` alone.
    // An input a `noDerivative` names gets none either, and for a
    // different reason: it is not held still, it is an auxiliary the
    // caller worked out from the other arguments, so its rate of
    // change is already accounted for by theirs. `derivative(
    // noDerivative = properties) = rho_ph_der` takes `(p, h,
    // properties, p_der, h_der)`; handing a `properties_der` as well
    // would be a sixth argument the rule does not have - and the
    // record has no derivative anybody could form.
    //
    // An input the annotation holds still gets no derivative handed to
    // it either: `derivative(zeroDerivative = delta) = regRoot_der`
    // says the rule is the one for a `delta` that does not change, so
    // the rule function takes `(x, delta, der_x)` and not `der_delta`.
    let differentiable: Vec<bool> = function_components(registry, class, 0)
        .iter()
        .filter(|component| component.causality == Causality::Input)
        .map(|component| {
            is_real(registry, component, &class.name, &class.imports)
                && !class.derivative_needs_still.contains(&component.name)
                && !class.derivative_unseeded.contains(&component.name)
        })
        .collect();
    let seeded = differentiable.iter().filter(|real| **real).count();
    let (given, wanted) = (inputs(of), args.len() + seeded);
    if given != wanted {
        return Err(format!(
            "`{named}` is the derivative of `{}`, so it takes {wanted} inputs - what `{}` \
             takes, and then one derivative for each - but it takes {given}",
            class.name, class.name
        ));
    }
    // The names standing in for the derivatives are the compiler's own,
    // so nothing a model can write collides with them.
    let seeds: Vec<(String, Expr)> = args
        .iter()
        .enumerate()
        .filter(|(index, _)| differentiable.get(*index).copied().unwrap_or(true))
        .map(|(index, argument)| (format!("$seed{index}"), argument.clone()))
        .collect();
    let handed: Vec<Expr> = args
        .iter()
        .cloned()
        .chain(seeds.iter().map(|(name, _)| Expr::Ref(name.clone())))
        .collect();
    let seeded_shapes: Vec<Vec<i64>> = args
        .iter()
        .enumerate()
        .filter(|(index, _)| differentiable.get(*index).copied().unwrap_or(true))
        .filter_map(|(index, _)| shapes.get(index).cloned())
        .collect();
    let shapes: Vec<Vec<i64>> = shapes.iter().cloned().chain(seeded_shapes).collect();
    let rule = inline_function(of, &handed, &shapes, consts, registry, depth + 1)?;
    // A seed stands for one argument's derivative, and an argument may
    // be an array: `h_pTX(p, T, X)` takes the mass fractions whole, and
    // its rule reads `dX[1]` and `dX[2]`. Kept as one seed holding the
    // array, it was a list where every later pass wants a number, and
    // every moist-air medium was refused for its default enthalpy. The
    // rule names each element of the seed on its own, so each element
    // is a seed of its own, differentiated from its own argument.
    let seeds = match array_seeds_open() {
        false => seeds,
        true => {
            let mut split = Vec::with_capacity(seeds.len());
            for (name, argument) in seeds {
                split_seed(&name, argument, &mut split);
            }
            split
        }
    };
    Ok((rule, seeds))
}

/// One seed per element of an array argument, named as the flat model
/// names an element: `$seed2[1]`, `$seed2[1,2]`.
fn split_seed(name: &str, argument: Expr, out: &mut Vec<(String, Expr)>) {
    match argument {
        Expr::Array(items) => {
            for (index, item) in items.into_iter().enumerate() {
                split_seed_under(name, &[index + 1], item, out);
            }
        }
        other => out.push((name.to_string(), other)),
    }
}

fn split_seed_under(name: &str, at: &[usize], argument: Expr, out: &mut Vec<(String, Expr)>) {
    match argument {
        Expr::Array(items) => {
            for (index, item) in items.into_iter().enumerate() {
                let mut deeper = at.to_vec();
                deeper.push(index + 1);
                split_seed_under(name, &deeper, item, out);
            }
        }
        other => {
            let subscripts: Vec<String> = at.iter().map(|i| i.to_string()).collect();
            out.push((format!("{name}[{}]", subscripts.join(",")), other));
        }
    }
}

/// Whether an array argument's derivative is handed to a rule element
/// by element. `OXIDELICA_NO_ARRAY_SEEDS` closes the road, so that one
/// binary gives both numbers.
fn array_seeds_open() -> bool {
    std::env::var_os("OXIDELICA_NO_ARRAY_SEEDS").is_none()
}

/// Execute a function body symbolically and return every output, in
/// declaration order, as `(name, expression)`. Arguments are matched
/// positionally, then by name (`f(x, precision = 6)`); an input left
/// unmatched falls back to its declared default.
pub(super) fn inline_function_outputs(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
) -> Result<Vec<(String, Expr)>, String> {
    let mut checks = Vec::new();
    let files = files::mark();
    let outputs = inline_body(class, args, shapes, consts, registry, depth, &mut checks)
        .inspect_err(|_| {
            files::lose_since(files, "a call that changes them could not be written out");
        })?;
    if outputs.is_empty() {
        return Err(format!("function `{}` declares no output", class.name));
    }
    // What the body answers with is written in the terms of the
    // package it was written in: `reference_h + (T - reference_T)*
    // cp_const` names constants of the medium, and inside the medium a
    // bare name is the right way to say it. Inlined into the model
    // nothing encloses them any more and the walk outwards has no
    // medium to walk to - so they travel with the body, substituted
    // here, where the package is still known.
    //
    // Only while a parameter is being settled, and only where a name
    // is left standing at all. A constant carries a unit and the
    // number replacing it does not, so folding one into an equation
    // reads kelvin against joules per kilogram and refuses a sound
    // model; a parameter wants the digit and has no such reader.
    let outputs = match constants::SETTLING_PARAMETER.with(|on| on.get()) {
        false => outputs,
        true => outputs
            .into_iter()
            .map(|(name, value)| {
                let value = match holds_a_name(&value) {
                    false => value,
                    true => constants::substitute_class_constants(
                        &value,
                        registry,
                        &class.name,
                        &class.imports,
                        &constants::names_of_the_top(&value, registry),
                    ),
                };
                (name, value)
            })
            .collect(),
    };
    // An `assert` in a function body cannot travel out through the
    // expression the call becomes, so it is set aside for the model
    // being built to take up.
    if !checks.is_empty() {
        algorithms::SET_ASIDE.with(|aside| aside.borrow_mut().extend(checks));
    }
    Ok(outputs)
}

/// Whether an expression still names anything, rather than being
/// arithmetic over numbers alone.
fn holds_a_name(expr: &Expr) -> bool {
    let mut found = false;
    expr.for_each(&mut |inner| {
        if matches!(inner, Expr::Ref(_)) {
            found = true;
        }
    });
    found
}

/// The checks a call makes, for a call that stands on its own as a
/// statement. Nothing receives its outputs, so what is left of it is
/// what its body asserted - and here, unlike in an expression, there
/// is somewhere for that to go.
pub(super) fn inline_function_checks(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
) -> Result<Vec<(Expr, String)>, String> {
    // A body written outside Modelica that answers with nothing is
    // there for what it does rather than for what it says:
    // `Streams.print(...)` writes a line on the terminal. There is no
    // terminal here and no value to miss, so the call does nothing and
    // the run is the same run. A body that does answer is another
    // matter - its value is wanted, and it is refused below.
    if class.external
        && !class
            .components
            .iter()
            .any(|c| c.causality == Causality::Output)
    {
        // Save the one whose effect is a state this compiler holds in
        // the model instead: the impure generator's, handed over here
        // and drawn from by every `impureRandom` after.
        let sets = class
            .external_call
            .as_ref()
            .is_some_and(|call| call.called == super::impure::SET);
        if sets && !super::impure::draws_off() {
            super::impure::state_handed(class, args)?;
        }
        // And the ones whose effect is on files, which are carried out
        // on a sheet laid over the disk for the body to read back.
        return files::carried_out(class, args, consts, registry);
    }
    let mut checks = Vec::new();
    inline_body(class, args, shapes, consts, registry, depth, &mut checks)?;
    Ok(checks)
}

/// What to say about a function whose body is written outside
/// Modelica and which nobody here answers for.
///
/// The declaration says what is called and what it is handed, so the
/// refusal says it too: a name to look for is worth more than the fact
/// that there is one.
pub(super) fn outside_this_language(class: &ClassDef) -> String {
    let Some(call) = &class.external_call else {
        return format!(
            "`{}` has a body written outside Modelica, which this compiler cannot run",
            class.name
        );
    };
    // An argument is nearly always a name, and a name reads better as
    // itself than as the shape it is held in.
    let handed: Vec<String> = call
        .arguments
        .iter()
        .map(|argument| match argument {
            Expr::Ref(name) => name.clone(),
            other => names::sketch(other),
        })
        .collect();
    format!(
        "`{}` is `{}({})`{}, written outside Modelica; this compiler has none of its own for \
         that name, and no outside library was given",
        class.name,
        call.called,
        handed.join(", "),
        match &call.language {
            Some(language) => format!(" in {language}"),
            None => String::new(),
        }
    )
}

/// How many numbers a value written out holds. A matrix arrives as an
/// array of its rows, and what a body written here is handed is the
/// numbers themselves.
fn numbers_in(expr: &Expr) -> usize {
    match expr {
        Expr::Array(items) => items.iter().map(numbers_in).sum(),
        _ => 1,
    }
}

/// The numbers of a value written out, in order, where every one of
/// them is a number already.
fn numbers_laid(expr: &Expr, into: &mut Vec<f64>) -> bool {
    match expr {
        Expr::Array(items) => items.iter().all(|item| numbers_laid(item, into)),
        Expr::Number(value) => {
            into.push(*value);
            true
        }
        _ => false,
    }
}

/// An output laid out as places of `made`, with each place read off
/// the answer the body gave.
fn answered(value: &Expr, made: &Expr, answer: &[f64]) -> Expr {
    match value {
        Expr::Index(base, at) if base.as_ref() == made => match at.as_slice() {
            [Expr::Number(place)] => (*place as usize)
                .checked_sub(1)
                .and_then(|place| answer.get(place))
                .map_or_else(|| value.clone(), |number| Expr::Number(*number)),
            _ => value.clone(),
        },
        Expr::Array(items) => Expr::Array(
            items
                .iter()
                .map(|item| answered(item, made, answer))
                .collect(),
        ),
        _ => value.clone(),
    }
}

/// Whether a single local that came to a number is handed to the local
/// arrays written after it. `OXIDELICA_NO_SCALAR_HANDED` closes the
/// road, so that one binary gives both numbers.
fn scalar_handed_open() -> bool {
    std::env::var_os("OXIDELICA_NO_SCALAR_HANDED").is_none()
}

/// Whether an output's declared value is left out of the body until
/// the end, as it was before: the switch that lets one binary give
/// both numbers.
fn output_defaults_off() -> bool {
    super::lookup::table_media_held_back()
        || std::env::var_os("OXIDELICA_OUTPUT_DEFAULTS_OFF").is_some()
}

/// Whether the least-squares fit is left to whoever has LAPACK, as it
/// was before.
fn least_squares_off() -> bool {
    super::lookup::table_media_held_back()
        || std::env::var_os("OXIDELICA_LEAST_SQUARES_OFF").is_some()
}

/// A call of `dgelsy` with the counts of rows and columns written in
/// front of what it was handed, and how many numbers it answers with.
///
/// A refusal where the matrix did not arrive with two dimensions, or
/// the right-hand side is not a whole number of columns of that
/// height: those are shapes the declaration rules out, so meeting one
/// means the compiler lost track of a shape rather than that the model
/// is wrong.
fn least_squares_call(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
) -> Result<(Expr, usize), String> {
    let refused = || {
        format!(
            "`{}` is handed its matrix in a shape this compiler cannot read: {:?}",
            class.name,
            shapes.iter().take(2).collect::<Vec<_>>()
        )
    };
    let Some([rows, columns]) = shapes.first().map(Vec::as_slice) else {
        return Err(refused());
    };
    let (rows, columns) = (*rows as usize, *columns as usize);
    // The right-hand side is measured by its shape and not by what it
    // is written as: a name standing for a vector is one expression
    // and many numbers.
    let side = shapes
        .get(1)
        .map_or(0, |shape| shape.iter().product::<i64>().max(0) as usize);
    // The condition number is written out by every caller in the
    // library; one left to its default would be read off the end of
    // the right-hand side.
    if rows == 0 || !side.is_multiple_of(rows) || args.len() != 3 {
        return Err(refused());
    }
    let mut given = vec![Expr::Number(rows as f64), Expr::Number(columns as f64)];
    given.extend(args.iter().cloned());
    let answers = crate::outside::least_squares_answers(rows, columns, side / rows);
    Ok((Expr::Call("dgelsy".to_string(), given), answers))
}

/// Whether the singular value decomposition is left to whoever has
/// LAPACK, as it was before. `OXIDELICA_NO_SVD` is kept so that one
/// binary can be measured against itself over the whole library.
fn singular_values_off() -> bool {
    std::env::var_os("OXIDELICA_NO_SVD").is_some()
}

/// A call of `dgesvd` with the counts of rows and columns written in
/// front of the matrix, and how many numbers it answers with.
///
/// The same reason as the fit's: thirty numbers are five rows of six
/// or six of five, and the decomposition of one is not the other's.
fn singular_values_call(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
) -> Result<(Expr, usize), String> {
    let Some([rows, columns]) = shapes.first().map(Vec::as_slice) else {
        return Err(format!(
            "`{}` is handed its matrix in a shape this compiler cannot read: {:?}",
            class.name,
            shapes.first()
        ));
    };
    let (rows, columns) = (*rows as usize, *columns as usize);
    if rows == 0 || columns == 0 || args.len() != 1 {
        return Err(format!(
            "`{}` is handed {} argument(s) and a matrix of {rows} by {columns}, and is \
             written here for one matrix with something in it",
            class.name,
            args.len()
        ));
    }
    let mut given = vec![Expr::Number(rows as f64), Expr::Number(columns as f64)];
    given.extend(args.iter().cloned());
    let answers = match class_called(class) {
        "dgetrf" => crate::outside::factorization_answers(rows, columns),
        _ => crate::outside::singular_value_answers(rows, columns),
    };
    Ok((Expr::Call(class_called(class).to_string(), given), answers))
}

/// A call of `dgglse` with the counts of rows, of unknowns and of
/// equations written in front, and how many numbers it answers with.
///
/// The same reason as the fit's: how many numbers the two matrices and
/// their sides come to does not say how wide they are.
fn constrained_fit_call(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
) -> Result<(Expr, usize), String> {
    let read = match shapes {
        [matrix, side, held, to] if args.len() == 4 => {
            match (
                matrix.as_slice(),
                side.as_slice(),
                held.as_slice(),
                to.as_slice(),
            ) {
                ([m, n], [m2], [p, n2], [p2]) if m == m2 && n == n2 && p == p2 => {
                    Some((*m as usize, *n as usize, *p as usize))
                }
                _ => None,
            }
        }
        _ => None,
    };
    let Some((rows, columns, equations)) =
        read.filter(|(m, n, p)| crate::outside::constrained_fit_fits(*m, *n, *p))
    else {
        return Err(format!(
            "`{}` is written here for a matrix, its side, the equations and theirs, with no \
             more equations than unknowns and no more unknowns than rows and equations \
             together, and was handed {shapes:?}",
            class.name
        ));
    };
    let mut given: Vec<Expr> = [rows, columns, equations]
        .iter()
        .map(|count| Expr::Number(*count as f64))
        .collect();
    given.extend(args.iter().cloned());
    Ok((Expr::Call("dgglse".to_string(), given), columns + 1))
}

/// The name a body written outside Modelica is called by there.
fn class_called(class: &ClassDef) -> &str {
    class
        .external_call
        .as_ref()
        .map_or("", |call| call.called.as_str())
}

/// The outputs of a body written here, each taking its own place of
/// what the call answers with.
///
/// The answer is one flat list of numbers, in the order the outputs
/// were declared and each written out: an output of two numbers takes
/// two places. A scalar output is one place, and a call asked for one
/// place is written `f(...)[k]` - the same shape a walked body's
/// answer takes, so nothing downstream needs a second rule.
fn numbered_outputs(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    consts: &HashMap<String, f64>,
    given_shapes: &HashMap<String, Vec<i64>>,
    made: &Expr,
    answers: usize,
) -> Result<Vec<(String, Expr)>, String> {
    let place = |which: usize| {
        Expr::Index(
            std::sync::Arc::new(made.clone()),
            vec![Expr::Number(which as f64 + 1.0)],
        )
    };
    let declared = function_components(registry, class, 0);
    // `output Real Ho[:, :] = H` is as long as what it is bound to: an
    // input the call handed over, or one left to a binding of its own,
    // as `Zo` is bound to `Z` and `Z` to `H`.
    let bound_length = |output: &Component, which: usize| {
        let mut at = output;
        for _ in 0..declared.len() {
            let Some(Expr::Ref(name)) = &at.binding else {
                return None;
            };
            if let Some(shape) = given_shapes.get(name) {
                return shape.get(which).copied();
            }
            at = declared.iter().find(|c| &c.name == name)?;
        }
        None
    };
    let mut outputs = Vec::new();
    let mut taken = 0;
    for output in declared.iter().filter(|c| c.causality == Causality::Output) {
        // A length is nearly always a constant of the package the
        // function is written in - `stateOut[nState]` of a generator -
        // or a length the call handed over - `x[size(A, 1)]` of a
        // solver - and neither is a name an environment holds.
        // Each dimension read the same way, so a matrix of vectors -
        // what a decomposition answers with - is its rows in order.
        let mut lengths: Vec<usize> = Vec::new();
        for (which, dimension) in output.dimensions.iter().enumerate() {
            let named =
                substitute_class_constants(dimension, registry, &class.name, &class.imports, &[]);
            lengths.push(
                const_eval(&named, consts)
                    .map(|length| length as i64)
                    .or_else(|| dimension_value(&named, consts, given_shapes))
                    .or_else(|| match dimension {
                        Expr::ColonSubscript => bound_length(output, which),
                        _ => None,
                    })
                    .ok_or_else(|| {
                        format!(
                            "`{}` answers with `{}`, whose length this compiler cannot see",
                            class.name, output.name
                        )
                    })? as usize,
            );
        }
        fn laid_out(lengths: &[usize], from: usize, place: &dyn Fn(usize) -> Expr) -> Expr {
            match lengths.split_first() {
                None => place(from),
                Some((length, rest)) => {
                    let each: usize = rest.iter().product();
                    Expr::Array(
                        (0..*length)
                            .map(|step| laid_out(rest, from + step * each, place))
                            .collect(),
                    )
                }
            }
        }
        let said = laid_out(&lengths, taken, &place);
        taken += lengths.iter().product::<usize>();
        outputs.push((output.name.clone(), said));
    }
    if taken != answers {
        return Err(format!(
            "`{}` answers with {taken} number(s), and the body written here answers with \
             {answers}",
            class.name
        ));
    }
    Ok(outputs)
}

/// Whether a declaration is of `Real`, following the aliases a library
/// wraps it in: `SI.Voltage` is a `Real` and so is `Modelica.Units.SI
/// .Time`, while an `Integer`, a `Boolean` or an `ExternalObject` is
/// not. What this decides is which inputs of a function have a rate of
/// change to be handed alongside them.
fn is_real(
    registry: &HashMap<&str, &ClassDef>,
    component: &Component,
    scope: &str,
    imports: &[(String, String)],
) -> bool {
    let mut named = component.type_name.clone();
    // Each step of the chain is a name written inside the class that
    // came before it: `SI.Temperature` is `ThermodynamicTemperature`
    // as `Modelica.Units.SI` spells it, and looking that up from where
    // the declaration stands finds nothing. So the place to look moves
    // along with the name.
    let mut scope = scope.to_string();
    let mut imports = imports.to_vec();
    for _ in 0..MAX_DEPTH {
        if named == "Real" {
            return true;
        }
        let Some(of) = lookup(registry, &named, &scope, &imports) else {
            return false;
        };
        let Some(alias) = &of.alias_of else {
            return false;
        };
        named = alias.0.clone();
        scope = of.name.clone();
        imports = of.imports.clone();
    }
    false
}

/// Every declaration of a function, its bases' first.
///
/// A function may say only what it does - `redeclare function extends
/// bubbleEnthalpy` - and leave what it takes and answers with to the
/// one it extends. The base's declarations come first, since that is
/// the order the arguments are given in.
/// The body a function runs: its own, or the one it inherited.
///
/// A function may say what it takes and answers with in one class and
/// how it works in another - `loadResource` of the standard library
/// extends the declaration from one base and the algorithm from a
/// second. A class that writes an algorithm of its own means that
/// one; a class that writes none runs the first it inherits.
fn function_body<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &'a ClassDef,
    depth: usize,
) -> &'a [Statement] {
    // A function the base declared and left for another to write is
    // written in the class it was asked under: `PartialMedium` states
    // `dynamicViscosity` and every medium redeclares it with a body.
    // Asked under the medium, the medium's own is the one that runs.
    // A function left deliberately unwritten is looked for in the
    // class it was asked under: `partial` is how a base says the body
    // belongs to whoever redeclares it, and `PartialMedium` states
    // `dynamicViscosity` for every medium to write. The redeclaration
    // may write it outright or take it from a base of its own, which
    // is what `redeclare function extends` says.
    if class.algorithm.is_empty() && class.partial && depth == 0 {
        let under = asked_under(class);
        if under != class.name {
            if let Some(tail) = class.name.rsplit_once('.').map(|(_, tail)| tail) {
                // Written by the class asked under, or inherited by
                // it: a medium says `redeclare function extends
                // setState_pTX` in a package of its own, and the one
                // that reaches the medium is the one that runs.
                let theirs = lookup(registry, tail, &under, &class.imports);
                if let Some(theirs) = theirs.filter(|found| found.name != class.name) {
                    let body = function_body(registry, theirs, depth + 1);
                    if !body.is_empty() {
                        return body;
                    }
                }
            }
        }
    }
    if !class.algorithm.is_empty() || depth > MAX_DEPTH {
        return &class.algorithm;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        };
        if let Some(base) = base {
            let body = function_body(registry, base, depth + 1);
            if !body.is_empty() {
                return body;
            }
        }
    }
    &class.algorithm
}

pub(super) fn function_components(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
) -> Vec<Component> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        };
        if let Some(base) = base {
            let mut inherited = function_components(registry, base, depth + 1);
            // What the `extends` wrote on an inherited input is that
            // input's value here: `function g2 = g(final checkLimits =
            // false)` is how the moist air takes IF97's region 2
            // without its validity checks, and read with the base's
            // own default the checks it switched off fired on the
            // first temperature of a bracket below freezing.
            if base_modifiers_open() {
                for (name, value) in &extend.modifiers {
                    if let Some(held) = inherited.iter_mut().find(|held| held.name == *name) {
                        held.binding = Some(value.clone());
                    }
                }
            }
            out.extend(inherited);
        }
    }
    for component in &class.components {
        // What the class writes for itself replaces what it inherited
        // of that name rather than joining it.
        out.retain(|kept: &Component| kept.name != component.name);
        out.push(component.clone());
    }
    out
}

/// Whether a function's `extends` modifiers give the inherited inputs
/// their values. `OXIDELICA_NO_FUNCTION_BASE_MODIFIERS` reads the base's
/// own defaults, as before, so that one binary gives both numbers.
fn base_modifiers_open() -> bool {
    std::env::var_os("OXIDELICA_NO_FUNCTION_BASE_MODIFIERS").is_none()
}

/// What a body came to last time it was handed exactly this, for as
/// long as one class is being instantiated.
///
/// A model asks the same question of the same body over and over: the
/// transistor bodies of `Spice3` are written out four million times
/// between them, and a hundred thousand of those askings are
/// different. What a body answers depends on what it was handed, on
/// the shapes it was handed, and on the parameter values in view -
/// and the last of those is what stands still while one class is
/// instantiated, which is why the remembering lives exactly that long.
type Remembered = Result<(Vec<(String, Expr)>, Vec<(Expr, String)>), String>;

thread_local! {
    static INLINED: std::cell::RefCell<HashMap<String, Remembered>> =
        std::cell::RefCell::new(HashMap::new());
    static REMEMBERING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // The bodies whose folding is under way right now, keyed without
    // the depth. A body written in a base and folded under the name it
    // was reached by - `enthalpy_pT` folded under a medium - resolves
    // an input that is a constant of that medium, and settling that
    // constant walks the medium's whole basket, `h_default` among them,
    // which is this same body again. The cache above misses it because
    // its key carries the depth and the second asking is one deeper.
    // This does not: the same class asked the same thing under the same
    // name, already on the stack, is a circle rather than a nesting,
    // and the call is left standing so the run walks it once instead of
    // the fold going round for ever.
    static FOLDING: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
}

thread_local! {
    // The functions whose bodies are being walked, innermost last. The
    // arguments a body hands on are written in that body's scope, so
    // a bare name among them is looked for from there - not from the
    // function being called, which may live in another library
    // altogether.
    static WALKING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The body whose arguments are being bound is the caller's while this
/// stands.
struct Walking;

impl Walking {
    fn enter(name: &str) -> Self {
        WALKING.with(|held| held.borrow_mut().push(name.to_string()));
        Walking
    }

    /// The function whose body wrote the call now being bound.
    fn caller() -> Option<String> {
        WALKING.with(|held| held.borrow().last().cloned())
    }
}

impl Drop for Walking {
    fn drop(&mut self) {
        WALKING.with(|held| {
            held.borrow_mut().pop();
        });
    }
}

/// A body marked as folding while this stands, unmarked when it falls.
struct Folding(String);

impl Drop for Folding {
    fn drop(&mut self) {
        FOLDING.with(|held| {
            held.borrow_mut().remove(&self.0);
        });
    }
}

/// Remember what bodies come to while this stands, and forget it when
/// it falls: one class is being instantiated, and its parameter values
/// do not move while it is.
pub(super) struct Inlined(HashMap<String, Remembered>, bool);

impl Inlined {
    pub(super) fn open() -> Self {
        // The expansions of the class above are answers to questions
        // asked under its numbers, not this one's.
        super::arrays::EXPANDED.with(|held| held.borrow_mut().clear());
        let held = INLINED.with(|held| std::mem::take(&mut *held.borrow_mut()));
        let before = REMEMBERING.with(|on| on.replace(true));
        Inlined(held, before)
    }
}

impl Inlined {
    /// Forget what was remembered, because what a body would fold with
    /// has moved: a parameter this class holds has just been settled,
    /// and a body asked before it was settled may answer differently
    /// now.
    pub(super) fn forget() {
        INLINED.with(|held| held.borrow_mut().clear());
        super::arrays::EXPANDED.with(|held| held.borrow_mut().clear());
    }
}

/// Drop the refusals that were about a trip count, keeping every
/// answer the ledger worked for.
///
/// Forgetting the whole ledger on this beat is correct and costs
/// nearly twice the flattening time, because the successful foldings
/// it throws away are the dear half. A refusal about a trip count is
/// the only entry an element becoming a number can falsify, so it is
/// the only entry dropped.
pub(super) fn forget_trip_refusals() {
    INLINED.with(|held| {
        held.borrow_mut().retain(
            |_, told| !matches!(told, Err(why) if why.starts_with(algorithms::UNDECIDABLE_LOOP)),
        )
    });
}

impl Drop for Inlined {
    fn drop(&mut self) {
        INLINED.with(|held| *held.borrow_mut() = std::mem::take(&mut self.0));
        REMEMBERING.with(|on| on.set(self.1));
    }
}

/// Every name a function body mentions, gathered once and remembered.
///
/// What a body folds with is part of what it comes to, so the answers
/// remembered for one call are only the answers for another where
/// these are worth the same. A model's table of numbers holds
/// thousands and a body reads a handful, so the handful is what is
/// looked up rather than the table compared.
pub(super) fn names_read(class: &ClassDef) -> std::sync::Arc<Vec<String>> {
    thread_local! {
        static READ: std::cell::RefCell<HashMap<String, std::sync::Arc<Vec<String>>>> =
            std::cell::RefCell::new(HashMap::new());
    }
    if let Some(known) = READ.with(|read| read.borrow().get(&class.name).cloned()) {
        return known;
    }
    let mut names: Vec<String> = Vec::new();
    let mut note = |expr: &Expr| {
        algorithms::walk_expr(expr, &mut |node| {
            if let Expr::Ref(name) = node {
                names.push(name.clone());
            }
        });
    };
    for component in &class.components {
        for expr in component.binding.iter().chain(component.start.iter()) {
            note(expr);
        }
        for dimension in &component.dimensions {
            note(dimension);
        }
    }
    for statement in &class.algorithm {
        statement_expressions(statement, &mut note);
    }
    names.sort();
    names.dedup();
    let names = std::sync::Arc::new(names);
    READ.with(|read| read.borrow_mut().insert(class.name.clone(), names.clone()));
    names
}

/// Every expression a statement holds, its branches and loops among
/// them.
fn statement_expressions(statement: &Statement, note: &mut impl FnMut(&Expr)) {
    fn branches(branches: &[StatementBranch], note: &mut impl FnMut(&Expr)) {
        for branch in branches {
            if let Some(condition) = &branch.condition {
                note(condition);
            }
            for statement in &branch.body {
                statement_expressions(statement, note);
            }
        }
    }
    match statement {
        Statement::Assign(_, subscripts, value) => {
            for subscript in subscripts {
                note(subscript);
            }
            note(value);
        }
        Statement::TupleAssign(targets, value) => {
            for subscript in targets.iter().flatten().flat_map(|(_, at)| at) {
                note(subscript);
            }
            note(value);
        }
        Statement::If(inner) | Statement::When(inner) => branches(inner, note),
        Statement::For(_, over, body) => {
            if let Some(over) = over {
                note(over);
            }
            for statement in body {
                statement_expressions(statement, note);
            }
        }
        Statement::While(condition, body) => {
            note(condition);
            for statement in body {
                statement_expressions(statement, note);
            }
        }
        Statement::Assert(condition, _) => note(condition),
        Statement::Call(_, args) => {
            for arg in args {
                note(arg);
            }
        }
        Statement::Break | Statement::Return => {}
    }
}

thread_local! {
    /// The name a body was asked for, and the scope it was asked
    /// from: the pair the class alone cannot say.
    ///
    /// A media function is written once in `PartialMedium` and called
    /// as `Medium.prandtlNumber`, where `Medium` is the medium at
    /// hand. Its body then asks for `ThermodynamicState`, and asking
    /// under the class that wrote it lands on the empty record of the
    /// base rather than on the medium's own. Asking under the name it
    /// was called by lands on the medium - which is what the language
    /// means by a redeclaration reaching the functions that use it.
    static ASKED_AS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Let a body be worked out under the name it was asked for, and take
/// that name away again after.
pub(super) struct AskedAs;

impl AskedAs {
    /// The scope the caller worked out the head of the name to mean.
    pub(super) fn under(scope: &str) -> Option<AskedAs> {
        ASKED_AS.with(|held| held.borrow_mut().push(scope.to_string()));
        Some(AskedAs)
    }

    /// Whether a call's head is the path the called class actually has,
    /// so that nothing new is said by the name it was asked under.
    ///
    /// Compared part by part, never as a prefix of characters: a model
    /// that writes `package M = FlueGasSixComponents` and calls
    /// `M.h_TX` has the head `M`, and `Modelica.Media...` begins with
    /// that letter. Read as text the call was taken for one written by
    /// its full path, the medium was never asked under, and the body
    /// was walked in the base with its `X` unread - a refusal that
    /// depended on what the alias happened to be called.
    /// `OXIDELICA_HEAD_AS_TEXT` keeps the old reading so that one binary
    /// can be measured against itself over the whole library.
    pub(super) fn head_is_own_path(class_name: &str, head: &str) -> bool {
        if std::env::var_os("OXIDELICA_HEAD_AS_TEXT").is_some() {
            return class_name.starts_with(head);
        }
        class_name
            .strip_prefix(head)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    }

    /// The name a written path was asked as, where resolving it walked
    /// out of the class that was named into a base of it.
    ///
    /// `Medium.BaseProperties` resolves to the base that declares
    /// `BaseProperties`, and the medium the model named - the one
    /// place its own functions can be found - is dropped on the way.
    /// This holds on to it, so that a body written in the base can ask
    /// again under the name it was reached by.
    pub(super) fn resolving<'a>(
        written: &str,
        found: &ClassDef,
        registry: &HashMap<&'a str, &'a ClassDef>,
        scope: &str,
        imports: &[(String, String)],
    ) -> Option<AskedAs> {
        let Some((head, tail)) = written.rsplit_once('.') else {
            return AskedAs::by_another_name(written, found, registry, scope, imports);
        };
        let named = super::lookup::lookup(registry, head, scope, imports)?;
        // The name may be one the package has for a class of another.
        if named.class_aliases.iter().any(|a| a.name == tail) {
            let on = AskedAs::by_another_name(tail, found, registry, &named.name, &[]);
            if on.is_some() {
                return on;
            }
        }
        // Tested against the *resolved* head, not the written one. A
        // component written `Machines.ControlledPump pump` has a head
        // that the found class's full name never starts with, so a
        // test on the written head never fires and the component's own
        // package is pushed - standing over the whole instantiation
        // where a medium is expected.
        if found.name == named.name {
            return None;
        }
        let path = path_through(head, named, registry, scope, imports);
        if let Some((package, _)) = path.as_ref().and_then(|path| path.rsplit_once('.')) {
            return AskedAs::under(package);
        }
        // `S.A` written in `L` beside `S`, and asked under a package
        // that extends `L`: that package goes on being the one asked.
        // Not so where `S` only inherits `A`, as `package S = P0(k = 6)`
        // does: the values `A` reads are those of `S`.
        if !inherited_packages_forget()
            && named.kind == ClassKind::Package
            && !(super::constrained_packages::is_made(&named.name)
                || !AskedAs::head_is_own_path(&found.name, &named.name)
                    && !super::components::replaced_packages_keep_classes())
            && named
                .name
                .rsplit_once('.')
                .is_some_and(|(home, _)| asked_as_package(registry, home).is_some())
        {
            return None;
        }
        // A class found *inside* the head is not a reason to forget
        // the head. Resolution dropped nothing, true - but what comes
        // one step later does: `MoistAir.BaseProperties` extends the
        // interface's, and walking that `extends` re-enters
        // `PartialMedium.BaseProperties` as a class in its own right,
        // where the medium is gone and every constant answers the
        // interface's default. The head is the package those bases
        // are about to climb out of, so it is remembered here.
        AskedAs::under(&named.name)
    }

    /// The package a name with no path of its own leads through: one
    /// brought in by an `import`, `import P2.A;`, or given by a short
    /// class, `model Q = P2.A`.
    pub(super) fn by_another_name(
        written: &str,
        found: &ClassDef,
        registry: &HashMap<&str, &ClassDef>,
        scope: &str,
        imports: &[(String, String)],
    ) -> Option<AskedAs> {
        if written.contains('.') {
            return None;
        }
        let path = reached_through(written, found, registry, scope, imports)?;
        let (head, _) = path.rsplit_once('.')?;
        match registry.contains_key(head) {
            true => AskedAs::under(head),
            // `P1.S.A`, where `P1` inherits the package `S`.
            false => AskedAs::under(head.rsplit_once('.')?.0),
        }
    }

    /// The package the function of a tuple is asked through, `(y, b) =
    /// K.o(x)` or an `o` that an import brought, held while it is written
    /// out.
    pub(super) fn of_a_tuple(
        written: &str,
        found: &ClassDef,
        registry: &HashMap<&str, &ClassDef>,
        scope: &str,
        imports: &[(String, String)],
    ) -> Option<AskedAs> {
        if tuples_past_their_package() {
            return None;
        }
        let Some((head, _)) = written.rsplit_once('.') else {
            return AskedAs::by_another_name(written, found, registry, scope, imports);
        };
        if AskedAs::head_is_own_path(&found.name, head) {
            return None;
        }
        let package = super::lookup::lookup(registry, head, scope, imports)?;
        AskedAs::through(head, package, registry, scope, imports)
    }

    /// The package a body named through `head` is asked under.
    pub(super) fn through(
        head: &str,
        package: &ClassDef,
        registry: &HashMap<&str, &ClassDef>,
        scope: &str,
        imports: &[(String, String)],
    ) -> Option<AskedAs> {
        match path_through(head, package, registry, scope, imports) {
            Some(path) => AskedAs::under(path.rsplit_once('.')?.0),
            None => AskedAs::under(&package.name),
        }
    }

    /// The package an `extends` named, where the class it found is one
    /// that package inherits.
    ///
    /// `package P1 extends P0(k = 6)` gives `P1.A` the value 6, and a
    /// component `P1.A a` read it so, through [`AskedAs::resolving`].
    /// `extends P1.A` landed on the body `P0` wrote and forgot `P1`, so
    /// the same equations read the 1 of `P0`, without a word. Held only
    /// where the class is not written inside the package named: a base
    /// named by the path it stands at says nothing new, and holding that
    /// path would hide the medium a component was asked under.
    /// `OXIDELICA_EXTENDS_FORGETS_PACKAGE` gives the old reading back.
    pub(super) fn extending<'a>(
        written: &str,
        found: &ClassDef,
        registry: &HashMap<&'a str, &'a ClassDef>,
        scope: &str,
        imports: &[(String, String)],
    ) -> Option<AskedAs> {
        static FORGETS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let Some((head, _)) = written.rsplit_once('.') else {
            return AskedAs::by_another_name(written, found, registry, scope, imports);
        };
        if *FORGETS.get_or_init(|| std::env::var_os("OXIDELICA_EXTENDS_FORGETS_PACKAGE").is_some())
        {
            return None;
        }
        let named = super::lookup::lookup(registry, head, scope, imports)?;
        if let Some(path) = path_through(head, named, registry, scope, imports) {
            return AskedAs::under(path.rsplit_once('.')?.0);
        }
        (!AskedAs::head_is_own_path(&found.name, &named.name))
            .then(|| AskedAs::under(&named.name))
            .flatten()
    }

    /// The package a top model is written in, where that package is
    /// built on another.
    ///
    /// `Media.Examples.TwoPhaseWater` extends `StandardWater` and
    /// declares its example models inside itself, beside a `redeclare
    /// model extends BaseProperties`. What the medium's `extends` gave
    /// its constants - `final ph_explicit = true` - is written on the
    /// package, and a model reached by name alone has no dotted head
    /// for [`AskedAs::resolving`] to keep. Held here, the equations the
    /// model inherits from the interface read `ph_explicit` under the
    /// medium rather than as a name nothing declares.
    pub(super) fn enclosing_package(
        class: &ClassDef,
        registry: &HashMap<&str, &ClassDef>,
    ) -> Option<AskedAs> {
        if !bare_enclosing_open() {
            return None;
        }
        let (head, _) = class.name.rsplit_once('.')?;
        registry
            .get(head)
            .filter(|owner| owner.kind == ClassKind::Package && !owner.extends.is_empty())
            .and_then(|_| AskedAs::under(head))
    }

    /// The package a call was written in, where the function it found
    /// is inherited into that package from a base.
    ///
    /// `R134a_ph.R134a_liqofdT` calls `setSat_T`, which R134a does not
    /// redeclare: the name lands on the interface's body, whose own
    /// call to `saturationPressure` then looks where the interface
    /// wrote it and finds the partial one. The medium that redeclared
    /// it is the package the call was written in, and nothing said so:
    /// a mark is pushed for a call through a name of its own
    /// (`Medium.density`), and this one had none. Only where no mark
    /// already stands on that package's line, since a medium extending
    /// it says more than it does.
    pub(super) fn inherited_into(
        found: &ClassDef,
        scope: &str,
        registry: &HashMap<&str, &ClassDef>,
    ) -> Option<AskedAs> {
        let package = inherited_into_package(found, scope, registry)?;
        let standing = ASKED_AS.with(|held| held.borrow().last().cloned());
        if standing.is_some_and(|under| descends_from(registry, &under, &package)) {
            return None;
        }
        AskedAs::under(&package)
    }
}

/// Whether the package a class was reached through is forgotten where
/// the class has another name: `OXIDELICA_OTHER_NAMES_FORGET=1`, the old
/// reading.
pub(super) fn other_names_forget() -> bool {
    static FORGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORGET.get_or_init(|| std::env::var_os("OXIDELICA_OTHER_NAMES_FORGET").is_some())
}

/// Whether a package inside an inherited package forgets the package it
/// was named through: `OXIDELICA_INHERITED_PACKAGES_FORGET=1`, the old
/// reading.
pub(super) fn inherited_packages_forget() -> bool {
    static FORGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORGET.get_or_init(|| std::env::var_os("OXIDELICA_INHERITED_PACKAGES_FORGET").is_some())
}

/// The path to a package through the one that inherits it: `P1.S`, where
/// `package P1 extends L(k = 6)` and `S` is written in `L`. Nothing
/// where the package stands under the path it was named by. What is
/// read in `S` is read with the constants of `P1`.
pub(super) fn path_through(
    written: &str,
    found: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    if found.name == written || found.kind != ClassKind::Package || inherited_packages_forget() {
        return None;
    }
    // `package Z = P1.S` and `import P1.S` say where `S` was reached.
    let Some((head, tail)) = written.rsplit_once('.') else {
        return reached_through(written, found, registry, scope, imports);
    };
    let (home, own) = found.name.rsplit_once('.')?;
    if own != tail {
        return None;
    }
    let owner = lookup(registry, head, scope, imports)?;
    (owner.kind == ClassKind::Package
        && owner.name != home
        && descends_from(registry, &owner.name, home))
    .then(|| format!("{}.{tail}", owner.name))
}

/// The path to a class through the package that was named on the way and
/// only inherits it, or nothing where the class stands under its own
/// path. `found` is what the name came to.
///
/// With `package P2 extends P0(k = 6)` the names `model Q = P2.A`,
/// `import P2.A` and `redeclare model Q = P2.A` all came to the `A` of
/// `P0`, and read its `k`.
pub(super) fn reached_through(
    written: &str,
    found: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    if other_names_forget() {
        return None;
    }
    let (mut written, mut scope) = (written.to_string(), scope.to_string());
    let mut imports = imports.to_vec();
    for _ in 0..MAX_DEPTH {
        if written == found.name {
            return None;
        }
        let alias = |owner: &ClassDef, name: &str| {
            owner
                .class_aliases
                .iter()
                .find(|a| a.name == name && !a.redeclaration)
                .map(|a| a.target.clone())
        };
        if let Some((head, tail)) = written.rsplit_once('.') {
            // `model Q = S.A`, where the package asked for has another `S`.
            if let Some(path) = super::components::class_asked_under(registry, &written, &scope) {
                return (path != found.name).then_some(path);
            }
            let named = lookup(registry, head, &scope, &imports)?;
            if let Some(target) = alias(named, tail) {
                (written, scope, imports) = (target, named.name.clone(), named.imports.clone());
                continue;
            }
            if let Some(path) = path_through(head, named, registry, &scope, &imports) {
                return Some(format!("{path}.{tail}"));
            }
            return (named.kind == ClassKind::Package
                && !AskedAs::head_is_own_path(&found.name, &named.name))
            .then(|| format!("{}.{tail}", named.name));
        }
        if let Some((_, target)) = imports.iter().find(|(local, _)| *local == written) {
            if *target == written {
                return None;
            }
            (written, scope, imports) = (target.clone(), String::new(), Vec::new());
            continue;
        }
        // The walk out of the enclosing classes, for a short class.
        let mut at = Some(scope.as_str());
        let mut next = None;
        while let Some(holder) = at {
            if registry.contains_key(format!("{holder}.{written}").as_str()) {
                return None;
            }
            if let Some(owner) = registry.get(holder) {
                if let Some(target) = alias(owner, &written) {
                    next = Some((target, owner.name.clone(), owner.imports.clone()));
                    break;
                }
                if let Some((_, target)) = owner.imports.iter().find(|(l, _)| *l == written) {
                    next = Some((target.clone(), String::new(), Vec::new()));
                    break;
                }
            }
            at = holder.rsplit_once('.').map(|(up, _)| up);
        }
        if let Some(next) = next {
            (written, scope, imports) = next;
            continue;
        }
        // And last the packages opened whole, `import P2.*;`.
        let tail = found.name.rsplit('.').next()?;
        let opened = imports
            .iter()
            .filter(|(local, _)| local == WILDCARD_IMPORT && tail == written)
            .map(|(_, package)| format!("{package}.{written}"))
            .find(|path| {
                lookup(registry, path, "", &[]).is_some_and(|class| class.name == found.name)
            })?;
        (written, scope, imports) = (opened, String::new(), Vec::new());
    }
    None
}

/// Whether a call to a function inherited into the package it was
/// written in is worked out under that package.
/// `OXIDELICA_NO_INHERITED_INTO` closes the road, so that one binary
/// gives both numbers.
pub(super) fn inherited_into_open() -> bool {
    std::env::var_os("OXIDELICA_NO_INHERITED_INTO").is_none()
}

/// Whether a top model keeps the package it is written in as the name
/// it was asked under. `OXIDELICA_NO_BARE_ENCLOSING` closes the road,
/// so that one binary gives both numbers.
fn bare_enclosing_open() -> bool {
    std::env::var_os("OXIDELICA_NO_BARE_ENCLOSING").is_none()
}

impl Drop for AskedAs {
    fn drop(&mut self) {
        ASKED_AS.with(|held| {
            held.borrow_mut().pop();
        });
    }
}

/// The record a class keeps a place for, as the class asked under
/// redeclared it.
///
/// `PartialMedium` declares `ThermodynamicState` with no fields, and
/// every medium redeclares it with the ones it uses. A body of the
/// base building that record has to build the medium's, or it builds
/// a record with nothing in it.
pub(super) fn record_asked_under<'a>(
    record: &'a ClassDef,
    registry: &HashMap<&'a str, &'a ClassDef>,
) -> &'a ClassDef {
    // A place kept for another to fill: a record with no fields at
    // all, or one written as `redeclare record extends` - which adds
    // to whatever the class below it says rather than stating the
    // whole. `PartialTwoPhaseMedium` adds `phase` that way, and the
    // medium under it adds the four fields a state is really made
    // of; built as the middle one, a state comes out with the phase
    // and none of the rest.
    let adds_to_another = record.extends.iter().any(|extend| extend.from_base);
    let kept_for_another =
        record.kind == ClassKind::Record && (record.components.is_empty() || adds_to_another);
    let under = asked_under(record);
    if matches!(record.kind, ClassKind::Model | ClassKind::Block) {
        return class_asked_under(record, registry, &under);
    }
    let theirs = record
        .name
        .rsplit_once('.')
        .filter(|_| under != record.name && record.kind == ClassKind::Record)
        // Asked before the lookup, so that the switch takes away the
        // cost of the road as well as its outcome.
        .filter(|_| kept_for_another || inherited_member_scope_open())
        .and_then(|(_, tail)| lookup(registry, tail, &under, &record.imports))
        .filter(|found| found.kind == ClassKind::Record && found.name != record.name)
        // A record of the base with fields of its own is still
        // replaced where the package asked under writes `redeclare
        // record extends` of it: that writer says in so many words
        // that its record is this one and more. A function inherited
        // unredeclared and reached as `D.h` built the base's record
        // and read its default, a wrong number where `D` changed it.
        // One written whole over a `replaceable` record says as much.
        .filter(|found| {
            let said = adds_to(found) || (record.replaceable && !redeclared_whole_unheard());
            kept_for_another || (inherited_member_scope_open() && said)
        });
    theirs.unwrap_or(record)
}

/// A model or block reached through a package that extends the one
/// that wrote it, where that package says `redeclare model extends`
/// of it: the package's, which adds to the base's, is what the
/// component means. `D.U` with `D extends Base` and a `C` redeclared in
/// `D` builds `D.C` for `U`'s `C c`.
fn class_asked_under<'a>(
    class: &'a ClassDef,
    registry: &HashMap<&'a str, &'a ClassDef>,
    under: &str,
) -> &'a ClassDef {
    if under == class.name || !inherited_member_scope_open() {
        return class;
    }
    let Some((owner, tail)) = class.name.rsplit_once('.') else {
        return class;
    };
    if under == owner || !descends_from(registry, under, owner) {
        return class;
    }
    lookup(registry, tail, under, &class.imports)
        .filter(|found| found.name != class.name)
        .filter(|found| match adds_to(found) {
            true => found.kind == class.kind,
            // One that says all of it anew, `redeclare model T Real z =
            // 6; end T;` or `extends P0(redeclare model T = T6)`, stands
            // for the base's just as much, and `D.U` read the base's.
            false => {
                class.replaceable
                    && !found.partial
                    && found.kind.is_model()
                    && !redeclared_whole_unheard()
            }
        })
        .unwrap_or(class)
}

/// Whether only what a package extends in place is taken for a class its
/// base declares, and one redeclared whole is not:
/// `OXIDELICA_REDECLARED_WHOLE_UNHEARD=1`, the old reading.
pub(super) fn redeclared_whole_unheard() -> bool {
    static UNHEARD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHEARD.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARED_WHOLE_UNHEARD").is_some())
}

/// Whether a record is written as `redeclare record extends`, adding to
/// the one of that name below it.
fn adds_to(record: &ClassDef) -> bool {
    record.extends.iter().any(|extend| extend.from_base)
}

/// Whether a record with fields of its own is built as the one the
/// package asked under extends it into. `OXIDELICA_NO_INHERITED_MEMBER_SCOPE`
/// builds the base's, as before, so that one binary gives both numbers.
fn inherited_member_scope_open() -> bool {
    std::env::var_os("OXIDELICA_NO_INHERITED_MEMBER_SCOPE").is_none()
}

/// The scope a body is being worked out under: what it was asked as,
/// where that is known, and the class that wrote it otherwise.
/// Whether one class reaches another by extending it, however many
/// steps away.
///
/// The bases are resolved plainly - walking out of the scope rather
/// than through the whole machinery of names - because this is a
/// question about the shape of the registry, and asking it the long
/// way would colour the counts of every model that has no media in
/// it. What is found is remembered for as long as the registry stands.
pub(super) fn descends_from(registry: &HashMap<&str, &ClassDef>, from: &str, wanted: &str) -> bool {
    super::lookup::kindred_remembers(from, wanted, || reaches(registry, from, wanted, 0))
}

fn reaches(registry: &HashMap<&str, &ClassDef>, from: &str, wanted: &str, depth: usize) -> bool {
    if from == wanted {
        return true;
    }
    if depth > MAX_DEPTH {
        return false;
    }
    let Some(class) = registry.get(from) else {
        return false;
    };
    class.extends.iter().any(|extend| {
        super::lookup::plain_lookup(registry, &extend.base, &class.name)
            .is_some_and(|base| reaches(registry, &base.name, wanted, depth + 1))
    })
}

/// The function a call really means, where the name it was asked
/// under redeclared what the class it resolved to declares.
///
/// A medium redeclares `specificEnthalpy_pT` with a `region` its base
/// never had, and a call written against the medium hands one over.
/// Bound against the base's declaration that argument is an input
/// nothing has; asked under the medium, the medium's own function is
/// what the call means, and everything about it - the inputs, the
/// body - is read from that one class.
pub(super) fn function_asked_under<'a>(
    class: &'a ClassDef,
    registry: &HashMap<&'a str, &'a ClassDef>,
) -> &'a ClassDef {
    if class.kind != ClassKind::Function {
        return class;
    }
    let Some(under) = ASKED_AS.with(|held| held.borrow().last().cloned()) else {
        return class;
    };
    redeclared_under(class, registry, &under)
}

/// The function `under` means by the one `class` names: its own, where
/// it extends the package that wrote `class` and declares the same
/// name again, and `class` otherwise. What [`function_asked_under`]
/// asks of the mark, asked of a medium in hand.
pub(super) fn redeclared_under<'a>(
    class: &'a ClassDef,
    registry: &HashMap<&'a str, &'a ClassDef>,
    under: &str,
) -> &'a ClassDef {
    let Some((wrote, tail)) = class.name.rsplit_once('.') else {
        return class;
    };
    if class.kind != ClassKind::Function || under == wrote || !descends_from(registry, under, wrote)
    {
        return class;
    }
    super::lookup::lookup(registry, tail, under, &class.imports)
        .filter(|found| found.kind == ClassKind::Function && found.name != class.name)
        .unwrap_or(class)
}

/// The package a body written at `scope` stands in, where a function it
/// calls is inherited into that package from `callee`'s writer: the
/// medium the callee's own calls were meant to be read under. The same
/// question [`AskedAs::inherited_into`] asks on the road that inlines,
/// asked where bodies are carried out to the walk.
pub(super) fn inherited_into_package(
    callee: &ClassDef,
    scope: &str,
    registry: &HashMap<&str, &ClassDef>,
) -> Option<String> {
    if !inherited_into_open() || callee.kind != ClassKind::Function {
        return None;
    }
    let (wrote, _) = callee.name.rsplit_once('.')?;
    let mut enclosing = scope;
    let package = loop {
        if registry
            .get(enclosing)
            .is_some_and(|held| held.kind == ClassKind::Package)
        {
            break enclosing;
        }
        enclosing = enclosing.rsplit_once('.')?.0;
    };
    (package != wrote && descends_from(registry, package, wrote)).then(|| package.to_string())
}

/// A name that could not be found where it was written, looked for
/// once more under the name the body was reached by.
///
/// The body of a partial medium calls `specificEnthalpy_pT`, which a
/// package extending it declares; in the base there is no such
/// function, and in the medium the model named there is. Only the one
/// name already in hand is tried - nothing is searched for.
pub(super) fn found_under_the_asked_name<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    name: &str,
    scope: &str,
    imports: &[(String, String)],
) -> Option<&'a ClassDef> {
    let under = ASKED_AS.with(|held| held.borrow().last().cloned())?;
    if under == scope {
        return None;
    }
    // Only where the name the body was reached by is a relative of
    // the class the body belongs to. A medium extends the package
    // whose body is being worked out, and what it declares is what
    // that body meant; a name that happens to stand under some
    // unrelated class is not an answer to this call, and guessing one
    // is worse than refusing.
    let package = scope.rsplit_once('.').map(|(head, _)| head)?;
    if !descends_from(registry, &under, package) {
        return None;
    }
    super::lookup::lookup(registry, name, &under, imports)
}

pub(super) fn asked_under(class: &ClassDef) -> String {
    ASKED_AS.with(|held| {
        held.borrow()
            .last()
            .cloned()
            .unwrap_or_else(|| class.name.clone())
    })
}

/// The name a body is being worked out under, or nothing where none
/// was pushed. What a cache of answers has to hold in its key: the
/// same class asked under two media answers two things.
pub(super) fn asked_as_mark() -> String {
    ASKED_AS.with(|held| held.borrow().last().cloned().unwrap_or_default())
}

/// The package on the mark, where it descends from the one that
/// declared what is being asked.
///
/// The guard is the same `descends_from` every other reader of the
/// mark uses: a mark left standing by an unrelated caller says nothing
/// about a name of this package, and answering from it would be a
/// guess dressed as an answer.
pub(super) fn asked_as_package(registry: &HashMap<&str, &ClassDef>, owner: &str) -> Option<String> {
    let mut under = ASKED_AS.with(|held| held.borrow().last().cloned())?;
    // `X.N` made for the heir `X` is the `N` of `X`: what its classes read
    // from further out than `N` is asked of `X`.
    while under != owner
        && super::heirs_packages::made_for_an_heir(&under)
        && !descends_from(registry, &under, owner)
    {
        under.truncate(under.rfind('.')?);
    }
    if under == owner || !descends_from(registry, &under, owner) {
        return None;
    }
    registry
        .get(under.as_str())
        .filter(|found| found.kind == ClassKind::Package)?;
    Some(under)
}

/// Run a function body and give back what each output came to, with
/// the checks the body made collected into `checks`.
///
/// Asked the same thing twice, it answers the second from the first.
fn inline_body(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
    checks: &mut Vec<(Expr, String)>,
) -> Result<Vec<(String, Expr)>, String> {
    if !REMEMBERING.with(|on| on.get()) {
        return worked_body(class, args, shapes, consts, registry, depth, checks);
    }
    // How deep the asking is belongs to the question: a body that
    // will not come to an end is refused at a depth rather than by
    // what it was handed, and the same asking higher up may be
    // answered.
    //
    // So do the values the body folds with. Counting them was not
    // enough: two instances of the same class hand the same arguments
    // to the same body with the same number of values in view and
    // different values among them, and the second was answered with
    // the first's. Only the names the body actually reads are looked
    // up, since a model's table holds thousands and a body reads a
    // handful.
    let read = names_read(class);
    let mut folded: Vec<(&str, f64)> = read
        .iter()
        .filter_map(|name| Some((name.as_str(), *consts.get(name)?)))
        .collect();
    folded.sort_by_key(|(name, _)| *name);
    // And the name the body was asked under, where it says something
    // the class does not: the body's own records and its `partial`
    // functions are found through that name, so two media sharing one
    // wrapper of their base ask the same class the same arguments and
    // must not be given each other's answer.
    let under = asked_under(class);
    let under = match under == class.name {
        true => String::new(),
        false => under,
    };
    // A bare name among the arguments is read in the scope of the body
    // that wrote the call, so two callers handing over `steam` may mean
    // two different records. Only then does the caller belong to the
    // key: every other asking stays as shared as it was.
    let bare_argument = |arg: &Expr| match arg {
        Expr::Ref(name) => !name.contains('.'),
        Expr::NamedArg(_, value) => matches!(&**value, Expr::Ref(name) if !name.contains('.')),
        _ => false,
    };
    let caller = match enclosing_records_open() && args.iter().any(bare_argument) {
        true => Walking::caller().unwrap_or_default(),
        false => String::new(),
    };
    // And the files as the body finds them, once anything changed one.
    let files_before = files::number();
    let world = match files_before {
        0 => String::new(),
        changed => format!("files{changed}"),
    };
    let asked = format!(
        "{}|{under}|{caller}|{world}|{depth}|{folded:?}|{args:?}|{shapes:?}",
        class.name
    );
    if let Some(told) = INLINED.with(|held| held.borrow().get(&asked).cloned()) {
        let (outputs, said) = told?;
        checks.extend(said);
        return Ok(outputs);
    }
    // The same, without the depth: a body already folding when it is
    // reached again is a circle, not a nesting, and the depth-keyed
    // cache above cannot see it. Left standing here, the run walks it
    // once. A body that truly recurses - the m-phase winding halving
    // its phase count - hands different arguments each turn, so its key
    // moves and it is not caught.
    let circle = format!(
        "{}|{under}|{world}|{folded:?}|{args:?}|{shapes:?}",
        class.name
    );
    if FOLDING.with(|held| held.borrow().contains(&circle)) {
        return Err(format!("`{}` {NO_BOTTOM}", class.name));
    }
    FOLDING.with(|held| held.borrow_mut().insert(circle.clone()));
    let _folding = Folding(circle);
    let mut said = Vec::new();
    let draws_before = super::impure::draws_made();
    let answer = worked_body(class, args, shapes, consts, registry, depth, &mut said);
    let told: Remembered = match &answer {
        Ok(outputs) => Ok((outputs.clone(), said.clone())),
        Err(why) => Err(why.clone()),
    };
    // A body that drew from the impure generator is another draw each
    // time it is asked, so what it came to is not an answer to keep.
    // Nor is what a body that changed a file came to: asked again, it
    // changes it again.
    if super::impure::draws_made() == draws_before && files::number() == files_before {
        INLINED.with(|held| held.borrow_mut().insert(asked, told));
    }
    checks.extend(said);
    answer
}

/// Whether a length named by a scalar local of a body reads that
/// local's binding. `OXIDELICA_NO_LOCAL_LENGTHS` leaves it unmeasured.
fn local_lengths_open() -> bool {
    std::env::var_os("OXIDELICA_NO_LOCAL_LENGTHS").is_none()
}

/// Whether a partial function nobody redeclared is refused as that.
/// `OXIDELICA_NO_UNWRITTEN_PARTIAL` gives the old refusals back, so that
/// one binary gives both registers.
fn unwritten_partial_named() -> bool {
    std::env::var_os("OXIDELICA_NO_UNWRITTEN_PARTIAL").is_none()
}

/// The same, worked out rather than remembered.
fn worked_body(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
    depth: usize,
    checks: &mut Vec<(Expr, String)>,
) -> Result<Vec<(String, Expr)>, String> {
    crate::work::tick(crate::work::Step::Inlined);
    if depth > MAX_DEPTH {
        return Err(format!("`{}` {NO_BOTTOM}", class.name));
    }
    // A body the language or this compiler already answers for is
    // answered there rather than walked.
    if let Some(answer) = body_written_elsewhere(class, args, shapes, consts, registry)? {
        return Ok(answer);
    }
    // A function its base left `partial` and nothing redeclared is a
    // place kept for a body that never came. Refused as that, by name:
    // what it used to hear depended on what the call happened to hand
    // over - an empty state said an argument was missing, a full one
    // said an output was never assigned - and neither named the cause.
    if unwritten_partial_named()
        && class.partial
        && !class.external
        && class.external_call.is_none()
        && function_body(registry, class, 0).is_empty()
        && function_components(registry, class, 0)
            .iter()
            .all(|held| held.causality != Causality::Output || held.binding.is_none())
    {
        return Err(format!(
            "function `{}` is partial and nothing redeclared it with a body",
            class.name
        ));
    }

    let _files = files::Body::open();
    // What a function takes and answers with may be written in a base
    // of it: `redeclare function extends bubbleEnthalpy` says only what
    // the body is, and the base says what goes in and comes out.
    let declared = function_components(registry, class, 0);
    let inputs: Vec<&Component> = declared
        .iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    let outputs: Vec<&Component> = declared
        .iter()
        .filter(|c| c.causality == Causality::Output)
        .collect();
    let mut bindings: HashMap<String, Expr> = HashMap::new();
    let mut given_shapes: HashMap<String, Vec<i64>> = HashMap::new();
    bind_the_arguments(
        class,
        args,
        shapes,
        &inputs,
        registry,
        &mut bindings,
        &mut given_shapes,
    )?;
    records_by_their_own_fields(class, &inputs, registry, &mut bindings);
    // From here on the arguments this body hands to others are written
    // in its own scope.
    let _walking = Walking::enter(&class.name);
    // Whatever the call left unsaid falls back to the input's own
    // default. Defaults may name earlier inputs, so they are resolved
    // against what is already bound.
    for input in &inputs {
        // A record was bound field by field, so its own name is not
        // among the bindings and it is not missing either.
        let field_prefix = format!("{}.", input.name);
        let bound = bindings.contains_key(&input.name)
            || bindings.keys().any(|name| name.starts_with(&field_prefix));
        if !bound {
            // A redeclaration may have filled this one in:
            // `redeclare function f = g(a = 1)` is partial
            // application written where a declaration goes, and the
            // pumps of the standard library ask for their
            // characteristics that way.
            let filled = super::statements::filled_inputs_for_call(&class.name)?.and_then(|held| {
                held.iter()
                    .find(|(name, _)| name == &input.name)
                    .map(|(_, value)| value.clone())
            });
            if let Some(value) = filled {
                bindings.insert(input.name.clone(), value);
                continue;
            }
            let Some(default) = &input.binding else {
                return Err(format!(
                    "function `{}` is missing its argument `{}`",
                    class.name, input.name
                ));
            };
            // A default may name a constant of a class - `input Real
            // eps = 100*Modelica.Constants.eps` is how the standard
            // library keeps a normalization off zero - and the name
            // means what it meant where it was written, not where the
            // call is.
            let default =
                substitute_class_constants(default, registry, &class.name, &class.imports, &[]);
            let mut default = substitute_refs(&default, &bindings);
            // A default that reads a file is read as the call is made.
            if files::calls_a_read(&default, registry, &class.name, &class.imports) {
                let shapes = Shapes {
                    sizes: &given_shapes,
                    loop_vars: &HashMap::new(),
                    consts,
                    records: no_records(),
                };
                default = expand(
                    &default,
                    &shapes,
                    registry,
                    &class.name,
                    &class.imports,
                    depth + 1,
                )?
                .into_expr();
            }
            bindings.insert(input.name.clone(), default);
        }
    }
    // What the call handed in, which a local's value may name: the
    // multibody world builds an orientation from an axis vector that
    // way - `Real e_x[3] = if length(n_x) < 1e-10 then {1, 0, 0} else
    // normalize(n_x)` - and left unbound the body carried `n_x` out
    // with it, a name meaning nothing outside the function. A local
    // naming another local is left alone: the array layer reads an
    // element off a name and cannot read one off the list written in
    // its place.
    // The lengths the call decided go in first: a declared dimension
    // that is a colon measures nothing on its own, and a result sized
    // `size(v, 1)` reads its length back out of here.
    let mut sizes: HashMap<String, Vec<i64>> = given_shapes;
    // What the call handed over as numbers: a result declared
    // `Integer[nState]` takes its length from the `nState` it was
    // given, and nowhere else says what that is.
    let given: HashMap<String, f64> = bindings
        .iter()
        .filter_map(|(name, value)| Some((name.clone(), const_eval(value, consts)?)))
        .collect();
    collect_shapes(registry, class, consts, &given, &mut sizes, 0);
    // A length may be a call rather than arithmetic: the polyphase
    // functions size their result
    // `[numberOfSymmetricBaseSystems(m)*(integer(m/...) - 1)]`, where
    // `m` is an input. Arithmetic alone cannot decide that, and the
    // shape it leaves unmeasured is what a `:` in the caller then has
    // nothing to read. Only the declarations the round above could not
    // measure are asked, and only against what the call handed in, so
    // a body whose lengths are plain numbers pays nothing.
    // Substituting the bindings rewrites the body's names into the
    // caller's - `m` becomes `conv.m` - so the numbers a length is read
    // against have to be the caller's, with what the call decided on
    // top of them.
    //
    // Copied only where there is a length left to measure. Nearly
    // every body says its lengths in plain numbers and the round above
    // measures them all, and every one of those was paying for a copy
    // of every number the model had settled.
    let unmeasured = || {
        class
            .components
            .iter()
            .any(|c| !c.dimensions.is_empty() && !sizes.contains_key(&c.name))
    };
    let caller_numbers = match unmeasured() {
        false => HashMap::new(),
        true => {
            let mut numbers = consts.clone();
            numbers.extend(given.iter().map(|(name, value)| (name.clone(), *value)));
            numbers
        }
    };
    // A length may be named by a local of the body that is itself one
    // number: `Integer N = size(V_flow_nominal, 1); Real P[N, N]` is
    // how the pump's polynomial curve sizes its matrix. The bindings
    // above hold the inputs and nothing of the locals, so `N` measured
    // nothing, the matrix took no shape, and `dgesv` was handed it as
    // four numbers where nine were written. The scalar locals' own
    // bindings are read as lengths too, in terms of what the call
    // handed in.
    let mut length_bindings = bindings.clone();
    if local_lengths_open() {
        for local in &class.components {
            if local.causality == Causality::None
                && local.dimensions.is_empty()
                && !length_bindings.contains_key(&local.name)
            {
                if let Some(value) = &local.binding {
                    length_bindings.insert(local.name.clone(), substitute_refs(value, &bindings));
                }
            }
        }
    }
    for component in &class.components {
        if component.dimensions.is_empty() || sizes.contains_key(&component.name) {
            continue;
        }
        let measured: Option<Vec<i64>> = component
            .dimensions
            .iter()
            .map(|dimension| {
                settled_in_body(
                    dimension,
                    &length_bindings,
                    &caller_numbers,
                    &sizes,
                    registry,
                    &class.name,
                    &class.imports,
                    depth,
                )
                .filter(|length| length.is_finite() && *length >= 0.0)
                .map(|length| length as i64)
            })
            .collect();
        // A local declared `[:, :]` is as long as its binding, and a
        // binding written as `fill(0, 0, 0)` says every axis while its
        // expansion, a list of nothing, says one. Read from the call,
        // so a matrix of no rows is not handed on as a vector.
        let measured = measured.or_else(|| {
            let binding = component.binding.as_ref()?;
            let Expr::Call(name, args) = binding else {
                return None;
            };
            let axes = match name.as_str() {
                "fill" => args.len().checked_sub(1)?,
                "zeros" | "ones" => args.len(),
                _ => return None,
            };
            (axes == component.dimensions.len())
                .then(|| {
                    (0..axes)
                        .map(|axis| super::constants::array_length(binding, axis))
                        .collect::<Option<Vec<i64>>>()
                })
                .flatten()
        });
        if let Some(measured) = measured {
            sizes.insert(component.name.clone(), measured);
        }
    }
    record_locals_as_declared(class, registry, &mut bindings, &mut sizes);
    let no_loop_vars = HashMap::new();
    // The body's own names are not records, and the caller's may be:
    // an argument substituted in carries the caller's spelling, so
    // the table that answers for it is the caller's.
    let in_view = body_records_in_view(class, &inputs, &bindings, registry);
    let _body_records = statements::Records::in_view(&in_view);
    let local_shapes = Shapes {
        sizes: &sizes,
        loop_vars: &no_loop_vars,
        consts,
        records: &in_view,
    };
    // Every check from here on - the ones a local's value makes while
    // it is worked out, and the ones the body makes when it runs - is
    // written in this body's names.
    let before_the_body = checks.len();
    let aside_before_the_body = algorithms::checks_mark();
    let mut handed: HashMap<String, Expr> = bindings.clone();
    for component in &class.components {
        if component.causality == Causality::None {
            if let Some(binding) = &component.binding {
                // A local that is one number is read here rather than
                // where it is used: `m = size(x, 1)` of a space-phasor
                // transform is written in terms of an input, and the
                // inputs are bound by now. Left to be read later it
                // would carry the input's name out of the body, and
                // out there the name means nothing.
                //
                // A local that is an array keeps its name, because the
                // array layer reads an element off a name and cannot
                // read one off a list written in its place.
                // A declaration value may name a constant of a class
                // the way a statement may - `Real Tlim = min(T,
                // data.TCRIT)` reads a constant of a record beside the
                // function - and it is read here, where the names mean
                // what they meant to whoever wrote them.
                let binding = &substitute_class_constants(
                    binding,
                    registry,
                    &class.name,
                    &class.imports,
                    &[],
                );
                let bound = match component.dimensions.is_empty() {
                    true => substitute_refs(binding, &bindings),
                    false => substitute_refs(binding, &handed),
                };
                // Where it comes to a number, it is stored as one: the
                // number of base systems of an m-phase winding is a
                // call, and a call is not something arithmetic alone
                // can decide an `if` by. Worked out once here, it is a
                // digit everywhere it is used.
                let bound = match settled_in_body(
                    &bound,
                    &HashMap::new(),
                    consts,
                    &sizes,
                    registry,
                    &class.name,
                    &class.imports,
                    depth,
                ) {
                    // A number the body alone fixes, declared with a
                    // unit, keeps the unit by becoming a name the flat
                    // model declares: see `mint_local_constant`.
                    Some(number) if component.dimensions.is_empty() => {
                        let fixed = !holds_a_name(binding);
                        fixed
                            .then(|| {
                                let unit = super::constants::unit_of_declaration(
                                    registry,
                                    component,
                                    &class.name,
                                    &class.imports,
                                )?;
                                super::constants::mint_local_constant(
                                    &class.name,
                                    &component.name,
                                    number,
                                    &unit,
                                )
                            })
                            .flatten()
                            .unwrap_or(Expr::Number(number))
                    }
                    _ => bound,
                };
                // A local array may be read by a later local, so it
                // joins what the next value is written against - but
                // only where its value is a name rather than a list
                // written out, since the array layer reads an element
                // off a name and cannot read one off a list.
                // A local array written out as a list is also bound
                // element by element - `Real e[3] = n; Real z[3] = e`
                // of a body that then reads `z[2]` comes through the
                // array layer as the name `e[2]`, and only an element
                // name answers that.
                // The value may be a call the array layer works out -
                // `Real e_z_aux[3] = cross(e_x, n_y_aux)` of the
                // multibody frames - and until it is worked out there
                // is no element to read.
                let worked = expand(
                    &bound,
                    &local_shapes,
                    registry,
                    &class.name,
                    &class.imports,
                    depth + 1,
                );
                // A single local of a record type is a record, and a
                // record is read field by field: `Complex b = Complex(2,
                // 3)` was bound whole as a list of two, the body then
                // read `b.im`, and nothing answered for that name. Its
                // fields are bound the way an input's are.
                let record_local = component.dimensions.is_empty()
                    && std::env::var_os("OXIDELICA_NO_RECORD_LOCAL_VALUES").is_none()
                    && lookup(registry, &component.type_name, &class.name, &class.imports)
                        .is_some_and(|of| of.kind == ClassKind::Record);
                if record_local {
                    let of = lookup(registry, &component.type_name, &class.name, &class.imports)
                        .expect("looked up above");
                    let fields = super::operators::record_fields_of(registry, of, 0);
                    if let Ok(Value::Array(items)) = &worked {
                        if items.len() == fields.len() {
                            for (field, item) in fields.iter().zip(items) {
                                let value = substitute_refs(&item.clone().into_expr(), &bindings);
                                let here = format!("{}.{field}", component.name);
                                handed.insert(here.clone(), value.clone());
                                bindings.insert(here, value);
                            }
                            continue;
                        }
                    }
                }
                // A single value read from a file or the place the body
                // stands in is what it was when the local was declared:
                // kept as the call, it would be asked again after a
                // statement below had changed the answer.
                let read_now = matches!(&worked, Ok(Value::Scalar(value))
                    if files::number() != 0 || files::holds_a_read(value));
                let bound = match (component.dimensions.is_empty() && !read_now, worked) {
                    (false, Ok(value)) => substitute_refs(&value.into_expr(), &bindings),
                    _ => bound,
                };
                // An array of records written out - `final Complex[2] t =
                // {Complex(..), Complex(..)}` of the ice's Gibbs function -
                // arrives as a list of lists, one per element, each in the
                // order the record declares its fields. Bound element by
                // element as plain numbers, `t[1].re` lost its record and
                // was refused as an array of two written out. Each
                // element's fields are bound under their own names instead.
                // `OXIDELICA_NO_RECORD_ARRAY_LOCALS` leaves the old binding.
                if !component.dimensions.is_empty() && record_array_locals_open() {
                    if let (Some(of), Expr::Array(items)) = (
                        lookup(registry, &component.type_name, &class.name, &class.imports)
                            .filter(|of| of.kind == ClassKind::Record),
                        &bound,
                    ) {
                        let fields = super::operators::record_fields_of(registry, of, 0);
                        let mut all = true;
                        let mut out = HashMap::new();
                        for (i, item) in items.iter().enumerate() {
                            match item {
                                Expr::Array(vals) if vals.len() == fields.len() => {
                                    for (f, v) in fields.iter().zip(vals) {
                                        out.insert(
                                            format!("{}[{}].{f}", component.name, i + 1),
                                            v.clone(),
                                        );
                                    }
                                }
                                _ => all = false,
                            }
                        }
                        if all {
                            handed.extend(out.clone());
                            bindings.extend(out);
                            continue;
                        }
                    }
                }
                if let Expr::Array(_) = &bound {
                    let mut elements = HashMap::new();
                    by_element(&component.name, &bound, &mut Vec::new(), &mut elements);
                    handed.extend(elements.clone());
                    bindings.extend(elements);
                }
                // A single local worked out to a number is offered to the
                // arrays as well: `Real d = 0.25; Real v[:] = d:d:1` sizes
                // an array by it, and an array is written against what was
                // handed, not against the singles.
                if component.dimensions.is_empty()
                    && matches!(bound, Expr::Number(_))
                    && scalar_handed_open()
                {
                    handed.insert(component.name.clone(), bound.clone());
                }
                bindings.insert(component.name.clone(), bound);
            }
        }
    }
    // An output given a value on its declaration holds that value from
    // the start of the body, the way a local does: `output Real
    // integral = 0.0` of `Polynomials.integralValue` is read inside the
    // loop that builds it up, `integral := u_high*(p[j]/(n - j + 1) +
    // integral)`, and with nothing seeded the first reading carried the
    // body's own name out into the flat model. Only a single number: an
    // array or a record output is built up by other roads.
    if !output_defaults_off() {
        for output in &outputs {
            if !output.dimensions.is_empty() || bindings.contains_key(&output.name) {
                continue;
            }
            let Some(value) = &output.binding else {
                continue;
            };
            let a_record = lookup(registry, &output.type_name, &class.name, &class.imports)
                .is_some_and(|of| of.kind == ClassKind::Record);
            if a_record {
                continue;
            }
            let value =
                substitute_class_constants(value, registry, &class.name, &class.imports, &[]);
            bindings.insert(output.name.clone(), substitute_refs(&value, &bindings));
        }
    }
    let mut assigned = Vec::new();
    // `Return` is simply an early landing here; the outputs are read
    // out the same way. A `break` with no loop has nowhere to go.
    // What the body asserts is written in the body's own names, and a
    // check travels out of the call while the names do not: a local
    // of the caller's body is nowhere in the flat model, so a check
    // carrying one reaches the run as a name nothing answers for.
    // The outputs are substituted on the way out; the checks are
    // taken from here on and given the same treatment.
    let unset = unset_locals(class, registry, &mut bindings);
    let _a_function = statements::OutsideWhen::body();
    let _outputs =
        statements::BodyOutputs::naming(outputs.iter().map(|output| output.name.clone()).collect());
    if statements::execute(
        function_body(registry, class, 0),
        &mut bindings,
        &mut assigned,
        checks,
        consts,
        &sizes,
        registry,
        &class.name,
        &class.imports,
        depth + 1,
        false,
    )? == Flow::Break
    {
        return Err(format!(
            "`break` outside of a loop in function `{}`",
            class.name
        ));
    }
    // An output still unassigned at the end has no value to answer with.
    if !unset.is_empty() {
        for output in &outputs {
            let own = Expr::Ref(format!("{UNSET_OUTPUT}{}.{}", class.name, output.name));
            if bindings.get(&output.name) == Some(&own) {
                bindings.remove(&output.name);
            }
        }
    }
    for (condition, _) in checks.iter_mut().skip(before_the_body) {
        *condition = substitute_refs(condition, &bindings);
    }
    // A call inside this body left its own checks in the pile every
    // inlining shares, rather than in the list handed here. Those
    // carry this body's names just the same.
    algorithms::checks_rewritten(aside_before_the_body, &mut |check| {
        substitute_refs(check, &bindings)
    });
    let answers: Result<Vec<(String, Expr)>, String> = outputs
        .iter()
        .map(|output| {
            let name = &output.name;
            // A whole-array assignment bound the name itself;
            // per-element assignments bound `c[1]`, `c[2]`, ... -
            // gather them in order.
            if let Some(expr) = bindings.get(name) {
                return Ok((name.clone(), expr.clone()));
            }
            if let Some(dimensions) = sizes.get(name) {
                // An answer of more than one dimension is an array of
                // arrays, not a flat list: `den2[:, 2]` is read
                // `den2[i, 2]` by whoever was handed it, and a second
                // subscript has nowhere to go in a flat list.
                fn gathered(
                    name: &str,
                    dimensions: &[i64],
                    so_far: &mut Vec<i64>,
                    bindings: &HashMap<String, Expr>,
                    class: &str,
                ) -> Result<Expr, String> {
                    let Some((&length, rest)) = dimensions.split_first() else {
                        let element = element_name(name, so_far);
                        return bindings.get(&element).cloned().ok_or_else(|| {
                            format!("function `{class}` never assigns `{element}` of its output")
                        });
                    };
                    let mut items = Vec::new();
                    for index in 1..=length {
                        so_far.push(index);
                        items.push(gathered(name, rest, so_far, bindings, class)?);
                        so_far.pop();
                    }
                    Ok(Expr::Array(items))
                }
                let mut so_far = Vec::new();
                let items = gathered(name, dimensions, &mut so_far, &bindings, &class.name)?;
                return Ok((name.clone(), items));
            }
            // A record-typed output built up field by field - `v.x :=`,
            // `v.y :=`, as an operator record's constructor does - is
            // gathered into the record value its fields make.
            // Asked under the name the body was called by, the way an
            // input's record is: a medium's `setState_pTX` answers
            // with the state that medium redeclared, not with the
            // empty one its base kept a place for.
            let under = asked_under(class);
            let found = match under == class.name {
                true => lookup(registry, &output.type_name, &class.name, &class.imports),
                false => lookup(registry, &output.type_name, &under, &class.imports)
                    .or_else(|| lookup(registry, &output.type_name, &class.name, &class.imports)),
            };
            if let Some(record) = found.filter(|c| c.kind == ClassKind::Record) {
                // A field the body never assigned may have been given
                // on the declaration instead: `output Complex result(re
                // = re, im = im)` is how a record says what it is made
                // of without an algorithm at all.
                let declared = |field: &str| -> Option<Expr> {
                    let (_, value) = output.modifiers.iter().find(|(given, _)| given == field)?;
                    let value = substitute_class_constants(
                        value,
                        registry,
                        &class.name,
                        &class.imports,
                        &[],
                    );
                    Some(substitute_refs(&value, &bindings))
                };
                let held = record_fields_of(registry, record, 0);
                // A record with no fields at all is a place kept for
                // another to fill: `PartialMedium` declares its state
                // empty on purpose, and a medium redeclares it whole.
                // Answering with an empty list would hand the caller a
                // guess dressed as an answer - and the caller, finding
                // nothing to bind, would say the argument was missing,
                // which names a symptom two steps from its cause.
                if held.is_empty() {
                    return Err(format!(
                        "`{}` answers with `{}`, which declares no fields: it is a record \
                         kept for another to redeclare, and the redeclaration did not \
                         reach here{}",
                        class.name,
                        output.type_name,
                        statements::where_the_names_landed()
                    ));
                }
                let fields = held
                    .into_iter()
                    .map(|field| {
                        let member = format!("{name}.{field}");
                        bindings
                            .get(&member)
                            .cloned()
                            .or_else(|| gathered_record(&member, registry, class, &bindings))
                            .or_else(|| declared(&field))
                            // A variable of a function body starts at
                            // its `start` attribute, and a field of an
                            // output record is such a variable: what no
                            // branch assigned is what it started as.
                            // This is the language's own rule rather
                            // than a default invented here, which is
                            // what makes it a value and not a guess -
                            // the Spice3 precalculations lean on it,
                            // assigning eight fields of a record of
                            // forty and leaving the rest at the zero
                            // their declarations name.
                            .or_else(|| {
                                // A field whose declaration names no start
                                // has none to keep: the answer came back
                                // without it (12.4.4).
                                match record_fields::unset_field(&member, registry, class) {
                                    true => None,
                                    false => {
                                        record_fields::starts_at(&member, registry, &class.name)
                                    }
                                }
                            })
                            .ok_or_else(|| {
                                format!(
                                    "function `{}` never assigns `{member}` of its output, and \
                                     its declaration says nothing about it either",
                                    class.name
                                )
                            })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                return Ok((name.clone(), Expr::Array(fields)));
            }
            // The one value a declaration may give outright.
            if let Some(value) = &output.binding {
                let value =
                    substitute_class_constants(value, registry, &class.name, &class.imports, &[]);
                return Ok((name.clone(), substitute_refs(&value, &bindings)));
            }
            Err(format!(
                "function `{}` never assigns its output `{name}`",
                class.name
            ))
        })
        .collect();
    let mut answers = answers?;
    if !unset.is_empty() {
        for (_, answer) in &mut answers {
            *answer = read_when_set(answer, &unset, &class.name)?;
        }
        for (condition, _) in checks.iter_mut().skip(before_the_body) {
            *condition = read_when_set(condition, &unset, &class.name)?;
        }
    }
    Ok(answers)
}

/// What is said of a local read where no statement has assigned it.
const READ_UNSET: &str = "is read where no statement has assigned it";

/// Whether a body was refused for a name some road leaves without a value,
/// which the walk, knowing the road, may still answer for.
fn left_unset(why: &str) -> bool {
    why.contains(super::statements::UNSET_ON_A_ROAD) || why.contains(READ_UNSET)
}

/// What the name of an unassigned local starts with while its body is
/// written out.
const UNSET: &str = "$unset.";

/// The same for an output, which two roads are never joined over.
const UNSET_OUTPUT: &str = "$unset.$out.";

/// Whether a value is the one of an output nothing has assigned.
pub(super) fn is_unset_output(value: &Expr) -> bool {
    matches!(value, Expr::Ref(name) if name.starts_with(UNSET_OUTPUT))
}

/// Whether an output read before anything assigned it is the variable of
/// the caller that has its name: `OXIDELICA_OUTPUTS_READ_UNSET=1`.
fn outputs_read_unset() -> bool {
    static READ: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READ.get_or_init(|| std::env::var_os("OXIDELICA_OUTPUTS_READ_UNSET").is_some())
}

/// Whether a value is the one of a local nothing has assigned.
pub(super) fn is_unset(value: &Expr) -> bool {
    matches!(value, Expr::Ref(name) if name.starts_with(UNSET))
}

/// Whether a local read before anything assigned it is a zero, or the
/// variable of the caller that has its name: `OXIDELICA_LOCALS_READ_UNSET=1`.
fn locals_read_unset() -> bool {
    static READ: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READ.get_or_init(|| std::env::var_os("OXIDELICA_LOCALS_READ_UNSET").is_some())
}

/// Give every single local of a body that is declared with no value a name
/// of its own, so that a reading of it is known from a reading of what the
/// caller calls the same. What each would start at goes back beside it.
fn unset_locals(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
) -> HashMap<String, Expr> {
    let mut unset = HashMap::new();
    if locals_read_unset() || class.kind != ClassKind::Function {
        return unset;
    }
    for held in &class.components {
        let prefix = match held.causality {
            Causality::None => UNSET,
            Causality::Output if !outputs_read_unset() => UNSET_OUTPUT,
            _ => continue,
        };
        if !held.dimensions.is_empty()
            || held.binding.is_some()
            || held.start.is_some()
            || bindings.contains_key(&held.name)
            || lookup(registry, &held.type_name, &class.name, &class.imports)
                .is_some_and(|of| of.kind == ClassKind::Record)
        {
            continue;
        }
        // An output has no start to fall back on, and needs none: no joining
        // of two roads holds it, so what reaches an answer is read.
        let start = match held.causality {
            Causality::Output => Some(Expr::Number(0.0)),
            _ => record_fields::starts_at(&held.name, registry, &class.name),
        };
        let Some(start) = start else {
            continue;
        };
        let name = format!("{prefix}{}.{}", class.name, held.name);
        bindings.insert(held.name.clone(), Expr::Ref(name.clone()));
        unset.insert(name, start);
    }
    unset
}

/// A record held under `member` by its fields alone, put together.
fn gathered_record(
    member: &str,
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    bindings: &HashMap<String, Expr>,
) -> Option<Expr> {
    if record_fields::nested_records_whole() {
        return None;
    }
    let of = statements::record_at(member, registry, &class.name, &class.imports)?;
    let fields = record_fields_of(registry, of, 0);
    let values = fields
        .iter()
        .map(|field| {
            let below = format!("{member}.{field}");
            (bindings.get(&below).cloned())
                .or_else(|| gathered_record(&below, registry, class, bindings))
        })
        .collect::<Option<Vec<_>>>()?;
    (!values.is_empty()).then_some(Expr::Array(values))
}

/// An answer with the locals nothing assigned out of it, where no road
/// through its conditions comes to one (12.4.4). Joining two branches puts
/// the local in on the side that left it alone, and mostly nothing reads
/// that side.
fn read_when_set(
    answer: &Expr,
    unset: &HashMap<String, Expr>,
    class: &str,
) -> Result<Expr, String> {
    let mut held = false;
    answer.for_each(&mut |inside| {
        held = held || matches!(inside, Expr::Ref(name) if unset.contains_key(name));
    });
    if !held {
        return Ok(answer.clone());
    }
    match read_on_a_road(answer, unset, &mut Vec::new()) {
        Some(name) => Err(format!(
            "`{}` of `{class}` {READ_UNSET}",
            name.rsplit('.').next().unwrap_or(&name)
        )),
        None => Ok(substitute_refs(answer, unset)),
    }
}

/// The unassigned local a value comes to on some road through its
/// conditions. A condition met again below itself has one truth.
fn read_on_a_road(
    value: &Expr,
    unset: &HashMap<String, Expr>,
    taken: &mut Vec<(Expr, bool)>,
) -> Option<String> {
    match value {
        Expr::Ref(name) => unset.contains_key(name).then(|| name.clone()),
        Expr::If(condition, then, other) => {
            if let Some((_, truth)) = taken.iter().find(|(known, _)| *known == **condition) {
                let side = if *truth { then } else { other };
                return read_on_a_road(side, unset, taken);
            }
            if let Some(name) = read_on_a_road(condition, unset, taken) {
                return Some(name);
            }
            for (side, truth) in [(then, true), (other, false)] {
                taken.push(((**condition).clone(), truth));
                let found = read_on_a_road(side, unset, taken);
                taken.pop();
                if found.is_some() {
                    return found;
                }
            }
            None
        }
        _ => {
            let mut found = None;
            value.map_children(&mut |child| {
                if found.is_none() {
                    found = read_on_a_road(child, unset, taken);
                }
                child.clone()
            });
            found
        }
    }
}

/// A function whose body is not Modelica: `external "builtin"` names
/// an operator the language already has, and `external "C"` names
/// something this compiler either answers for itself or refuses by
/// name.
///
/// `None` where the body is ordinary and the caller walks it.
///
/// Moved out of `worked_body` unchanged.
fn body_written_elsewhere(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    consts: &HashMap<String, f64>,
    registry: &HashMap<&str, &ClassDef>,
) -> Result<Option<Vec<(String, Expr)>>, String> {
    // `external "builtin" y = asin(u)` says the function is the
    // operator the language already has, given a place in a library's
    // tree. The call becomes a call to the operator, arguments in the
    // order they were written.
    if let Some(builtin) = &class.builtin {
        let output = class
            .components
            .iter()
            .find(|c| c.causality == Causality::Output)
            .ok_or_else(|| format!("function `{}` declares no output", class.name))?;
        return Ok(Some(vec![(
            output.name.clone(),
            Expr::Call(builtin.clone(), args.to_vec()),
        )]));
    }
    // A function whose body is written outside Modelica is read as far
    // as its declaration and no further. Where this compiler answers
    // for the name itself, the call is written as that name and left
    // standing for whoever can work it out; where nobody answers, the
    // refusal says which name was wanted.
    if class.external {
        // A draw of the impure generator: numbered here, and written
        // out as the state it moves once the `when` it stands in is.
        let draws = class
            .external_call
            .as_ref()
            .is_some_and(|call| call.called == super::impure::DRAW);
        if draws && !super::impure::draws_off() {
            return super::impure::draw(class).map(Some);
        }
        // A read of what the body before it changed is answered now.
        if let Some(read) = files::read_back(class, args, consts, registry)? {
            return Ok(Some(read));
        }
        let Some(call) = class.external_call.as_ref().filter(|call| {
            external::answered_here(&call.called) || crate::outside::written_here(&call.called)
        }) else {
            return Err(outside_this_language(class));
        };
        let bound = external_arguments_bound(class, args, call, registry)?;
        let args: &[Expr] = bound.as_deref().unwrap_or(args);
        let made = Expr::Call(call.called.clone(), args.to_vec());
        // A least-squares problem is handed over as a matrix of any
        // height and width, and the numbers alone do not say which:
        // twelve of them are three rows of four or four of three. So
        // the call carries the two counts in front, read off the shape
        // the matrix arrived in.
        if matches!(
            call.called.as_str(),
            "dgelsy" | "dgesvd" | "dgetrf" | "dgglse"
        ) {
            let held_back = match call.called.as_str() {
                "dgelsy" => least_squares_off(),
                // Its switch is asked where the name is looked up.
                "dgglse" => false,
                _ => singular_values_off(),
            };
            if held_back {
                return Err(outside_this_language(class));
            }
            let (made, answers) = match call.called.as_str() {
                "dgelsy" => least_squares_call(class, args, shapes)?,
                "dgglse" => constrained_fit_call(class, args, shapes)?,
                _ => singular_values_call(class, args, shapes)?,
            };
            let mut given_shapes: HashMap<String, Vec<i64>> = HashMap::new();
            for (input, shape) in function_components(registry, class, 0)
                .iter()
                .filter(|c| c.causality == Causality::Input)
                .zip(shapes)
            {
                given_shapes.insert(input.name.clone(), shape.clone());
            }
            return numbered_outputs(class, registry, consts, &given_shapes, &made, answers)
                .map(Some);
        }
        // A system whose right-hand side is a matrix, `solve2(A, B)` with
        // `B[n, m]`: the numbers alone do not say how wide the side is,
        // the same trouble as the fit's, so the two counts go in front
        // read off the shapes the arguments arrived in. A side of one
        // column keeps the road it always had.
        if call.called == "dgesv" && std::env::var_os("OXIDELICA_NO_SIDE_COLUMNS").is_none() {
            if let (Some([n, n2]), Some([rows, columns])) = (
                shapes.first().map(Vec::as_slice),
                shapes.get(1).map(Vec::as_slice),
            ) {
                if n == n2 && n == rows && *n > 0 && *columns > 1 && args.len() == 2 {
                    let (n, columns) = (*n as usize, *columns as usize);
                    let mut given = vec![Expr::Number(n as f64), Expr::Number(columns as f64)];
                    given.extend(args.iter().cloned());
                    let made = Expr::Call(crate::outside::SOLVE_COLUMNS.to_string(), given);
                    let mut given_shapes: HashMap<String, Vec<i64>> = HashMap::new();
                    for (input, shape) in function_components(registry, class, 0)
                        .iter()
                        .filter(|c| c.causality == Causality::Input)
                        .zip(shapes)
                    {
                        given_shapes.insert(input.name.clone(), shape.clone());
                    }
                    return numbered_outputs(
                        class,
                        registry,
                        consts,
                        &given_shapes,
                        &made,
                        n * columns + 1,
                    )
                    .map(Some);
                }
            }
        }
        // A body written here in Rust answers with numbers rather than
        // with a string, and may answer with several: the generators
        // give a value and the state they moved to. Each output takes
        // its own place of that answer, the way a walked body's does.
        let handed: Vec<usize> = args.iter().map(numbers_in).collect();
        if let Some((_, answers)) = crate::outside::shape(&call.called, &handed) {
            // The shapes the call handed over, under the names the
            // declaration knows them by: an answer as long as `size(A,
            // 1)` reads its length back out of here.
            let mut given_shapes: HashMap<String, Vec<i64>> = HashMap::new();
            for (input, shape) in function_components(registry, class, 0)
                .iter()
                .filter(|c| c.causality == Causality::Input)
                .zip(shapes)
            {
                given_shapes.insert(input.name.clone(), shape.clone());
            }
            let outputs = numbered_outputs(class, registry, consts, &given_shapes, &made, answers)?;
            // Where everything it was handed is a number already, the
            // answer is worked out here rather than left as a call for
            // later. A generator seeded by stepping itself ten times
            // is ten calls each nested in the one before, and left
            // standing that pile ran past the depth this compiler
            // follows, so the seed of every impure generator went to
            // the walk and stopped there. Only the generators: they
            // are what nests itself, and the solvers are left to fold
            // where they always have.
            if call.called.starts_with("ModelicaRandom_") && !super::impure::draws_off() {
                let mut given = Vec::new();
                if args.iter().all(|arg| numbers_laid(arg, &mut given)) {
                    if let Some(answer) = crate::outside::answer(&call.called, &given) {
                        return Ok(Some(
                            outputs
                                .into_iter()
                                .map(|(name, value)| (name, answered(&value, &made, &answer)))
                                .collect(),
                        ));
                    }
                }
            }
            return Ok(Some(outputs));
        }
        if crate::outside::written_here(&call.called) {
            return Err(format!(
                "`{}` is written here, and not for what it was handed: {} argument(s) of {} \
                 number(s) in all",
                call.called,
                handed.len(),
                handed.iter().sum::<usize>()
            ));
        }
        let output = class
            .components
            .iter()
            .find(|c| c.causality == Causality::Output)
            .ok_or_else(|| format!("function `{}` declares no output", class.name))?;
        // An answer declared an array is taken a place at a time: the
        // two-dimensional tables give both ends of their grid at once
        // - `output Real uMin[2]` - and the model holds each end as a
        // parameter of its own. Bound to the call whole, both ends
        // were the whole pair and neither could be worked out.
        if let [Expr::Number(length)] = output.dimensions.as_slice() {
            return Ok(Some(vec![(
                output.name.clone(),
                Expr::Array(
                    (1..=*length as i64)
                        .map(|index| {
                            Expr::Index(
                                std::sync::Arc::new(made.clone()),
                                vec![Expr::Number(index as f64)],
                            )
                        })
                        .collect(),
                ),
            )]));
        }
        // `readLine` answers with the line and with whether the file
        // had ended before it, the second through a pointer the C
        // writes. Its documentation says what that flag is: the line
        // asked for lies past the count of lines. So it is written as
        // exactly that, and answered by the same count `countLines`
        // gives, which is also how the line itself is counted.
        if call.called == "ModelicaInternal_readLine"
            && args.len() == 2
            && !external::file_counts_off()
        {
            let mut outputs = class
                .components
                .iter()
                .filter(|c| c.causality == Causality::Output);
            let (Some(line), Some(ended)) = (outputs.next(), outputs.next()) else {
                return Ok(Some(vec![(output.name.clone(), made)]));
            };
            let past = Expr::Rel(
                RelOp::Gt,
                std::sync::Arc::new(args[1].clone()),
                std::sync::Arc::new(Expr::Call(
                    "ModelicaInternal_countLines".to_string(),
                    vec![args[0].clone()],
                )),
            );
            return Ok(Some(vec![
                (line.name.clone(), made),
                (ended.name.clone(), past),
            ]));
        }
        // `scanInteger` writes both its answers through pointers, in the
        // order `nextIndex, number` after the three inputs, and names
        // neither as the answer. Given to the first output declared, the
        // number went to `nextIndex`: `Advanced.scanInteger("12 3")`
        // read 12 where the index after the number is 3, without a word,
        // and the tuple of the wrapper refused for want of a second.
        // Each output now takes the place the C writes for it.
        if (call.called == "ModelicaStrings_scanInteger"
            || (call.called == "ModelicaStrings_scanReal"
                && std::env::var_os("OXIDELICA_NO_SCAN_REAL").is_none())
            || (call.called == "ModelicaStrings_scanString"
                && std::env::var_os("OXIDELICA_NO_SCAN_STRING").is_none())
            || (call.called == "ModelicaStrings_scanIdentifier"
                && std::env::var_os("OXIDELICA_NO_SCAN_IDENTIFIER").is_none()))
            && call.answer.is_none()
            && call.arguments.len() == external::scan_arity(&call.called)
            && std::env::var_os("OXIDELICA_NO_SCAN_OUTPUTS").is_none()
        {
            // The three inputs the C is handed, bound to the wrapper's
            // inputs with their defaults: the C's list also names the
            // two outputs, which a binding of inputs cannot name, so it
            // is asked of the first three alone. `scanInteger(s)` with
            // the start left to its default of one is how the library
            // writes it.
            // `scanString` takes two inputs, the number scans three.
            let inputs = external::scan_arity(&call.called) - 2;
            let inputs_only = crate::ast::ExternalCall {
                arguments: call.arguments[..inputs].to_vec(),
                ..call.clone()
            };
            let bound = external_arguments_bound(class, args, &inputs_only, registry)?;
            let handed: Vec<Expr> = match bound {
                Some(bound) => bound,
                None => args[..args.len().min(inputs)].to_vec(),
            };
            let handed = handed.as_slice();
            let written = |at: usize| match &call.arguments[at] {
                Expr::Ref(name) => Some(name.clone()),
                _ => None,
            };
            let (Some(next), Some(number)) = (written(inputs), written(inputs + 1)) else {
                return Err(outside_this_language(class));
            };
            let answer = |output: &Component| {
                if output.name == next {
                    Some(Expr::Call(
                        external::next_index_of(&call.called).to_string(),
                        handed.to_vec(),
                    ))
                } else if output.name == number {
                    Some(Expr::Call(call.called.clone(), handed.to_vec()))
                } else {
                    None
                }
            };
            return class
                .components
                .iter()
                .filter(|c| c.causality == Causality::Output)
                .map(|output| {
                    answer(output)
                        .map(|value| (output.name.clone(), value))
                        .ok_or_else(|| outside_this_language(class))
                })
                .collect::<Result<Vec<_>, String>>()
                .map(Some);
        }
        return Ok(Some(vec![(output.name.clone(), made)]));
    }

    Ok(None)
}

/// What an external call is handed, worked out from the wrapper's
/// inputs, where the call to the wrapper named an argument or left one
/// to its default.
///
/// The wrapper's arguments used to go to the name outside exactly as
/// the call wrote them. That is right only when every input is given
/// in order: `Strings.compare("abc", "ABC", caseSensitive = false)`
/// carried its named argument to `ModelicaStrings_compare`, which is
/// not a Modelica function and has no names to bind it to, and
/// `compare("abc", "ABC")` carried two arguments to a body that takes
/// three. The wrapper's declaration says what goes outside -
/// `ModelicaStrings_compare(string1, string2, caseSensitive)` - so the
/// arguments are bound to the inputs the way a walked body binds them,
/// a missing one taking its default, and the declaration's list is
/// read with them in place.
///
/// `None` where the call gave every input in order, or where the
/// declaration's list or a default reads something other than the
/// inputs, which this binding cannot name. `OXIDELICA_NO_EXTERNAL_BINDING`
/// keeps the arguments as written.
pub(super) fn external_arguments_bound(
    class: &ClassDef,
    args: &[Expr],
    call: &crate::ast::ExternalCall,
    registry: &HashMap<&str, &ClassDef>,
) -> Result<Option<Vec<Expr>>, String> {
    if std::env::var_os("OXIDELICA_NO_EXTERNAL_BINDING").is_some() {
        return Ok(None);
    }
    let components = function_components(registry, class, 0);
    let inputs: Vec<&Component> = components
        .iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    let named = args.iter().any(|arg| matches!(arg, Expr::NamedArg(..)));
    if !named && args.len() >= inputs.len() {
        return Ok(None);
    }
    let is_input = |name: &str| inputs.iter().any(|input| input.name == name);
    let reads_only_inputs = |expr: &Expr| {
        let mut refs = Vec::new();
        expr.collect_refs(&mut refs);
        refs.iter().all(|name| is_input(name))
    };
    if !call.arguments.iter().all(reads_only_inputs) {
        return Ok(None);
    }
    let mut given: HashMap<String, Expr> = HashMap::new();
    let mut position = 0;
    for arg in args {
        match arg {
            Expr::NamedArg(name, value) => {
                if !is_input(name) {
                    return Err(format!(
                        "function `{}` has no input named `{name}`",
                        class.name
                    ));
                }
                if given.insert(name.clone(), (**value).clone()).is_some() {
                    return Err(format!(
                        "argument `{name}` of function `{}` is given twice",
                        class.name
                    ));
                }
            }
            positional => {
                let Some(input) = inputs.get(position) else {
                    return Err(format!(
                        "function `{}` takes {} input(s) and was handed more",
                        class.name,
                        inputs.len()
                    ));
                };
                given.insert(input.name.clone(), positional.clone());
                position += 1;
            }
        }
    }
    // A default may read an input given before it, as `n = size(x, 1)`
    // does; it is read with what was given, and a default reading
    // anything else is not this binding's to name.
    for input in &inputs {
        if given.contains_key(&input.name) {
            continue;
        }
        match &input.binding {
            Some(default) if reads_only_inputs(default) => {
                let value = super::names::substitute_refs(default, &given);
                given.insert(input.name.clone(), value);
            }
            Some(_) => return Ok(None),
            None => {
                return Err(format!(
                    "argument `{}` of function `{}` is not given and has no default",
                    input.name, class.name
                ))
            }
        }
    }
    Ok(Some(
        call.arguments
            .iter()
            .map(|argument| super::names::substitute_refs(argument, &given))
            .collect(),
    ))
}

/// What the call handed over, under the names the body knows them by.
///
/// An argument may be given in order or by name; a record arrives as
/// its fields, since the body reads them by name; and a `[:]` input is
/// as long as whatever was handed to it.
///
/// Moved out of `worked_body` unchanged.
fn bind_the_arguments(
    class: &ClassDef,
    args: &[Expr],
    shapes: &[Vec<i64>],
    inputs: &[&Component],
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
    given_shapes: &mut HashMap<String, Vec<i64>>,
) -> Result<(), String> {
    let mut named_seen = false;
    let mut position = 0;
    for (index, arg) in args.iter().enumerate() {
        if let Expr::NamedArg(name, value) = arg {
            let Some(input) = inputs.iter().find(|input| &input.name == name) else {
                return Err(format!(
                    "function `{}` has no input named `{name}`",
                    class.name
                ));
            };
            // A record handed over by name gets what a record handed
            // over in order already got. `Functions.h_T(data = data,
            // T = u)` is how every ideal gas reads its NASA
            // coefficients, and the named road bound the bare name
            // alone: the body then read `data.R_s` with nothing under
            // it, and the flat model was refused for a variable no
            // model ever wrote. The two roads differ in how the input
            // was found, not in what an argument means, so the same
            // resolution and the same field binding are done here.
            if bindings.contains_key(name) {
                return Err(format!(
                    "argument `{name}` of function `{}` is given twice",
                    class.name
                ));
            }
            let (value, whole) = match named_records_off() {
                true => ((**value).clone(), true),
                false => {
                    let resolved = record_argument(class, registry, value);
                    let value = resolved.unwrap_or_else(|| (**value).clone());
                    let whole = bind_record_argument(class, input, &value, registry, bindings)?;
                    (value, whole)
                }
            };
            if whole {
                bindings.insert(name.clone(), value);
            }
            named_seen = true;
        } else {
            if named_seen {
                return Err(format!(
                    "function `{}`: positional arguments must come before named ones",
                    class.name
                ));
            }
            let Some(input) = inputs.get(position) else {
                return Err(format!(
                    "function `{}` expects {} argument(s), got more",
                    class.name,
                    inputs.len()
                ));
            };
            // A `[:]` input is as long as whatever was handed to it.
            if !input.dimensions.is_empty() {
                if let Some(shape) = shapes.get(index) {
                    if !shape.is_empty() {
                        given_shapes.insert(input.name.clone(), shape.clone());
                        // The body reads the argument by the caller's
                        // name once the binding is substituted in, so
                        // `size(x, 1)` becomes `size(s.i, 1)` and has
                        // to find the length under that name too.
                        if let Expr::Ref(given) = arg {
                            given_shapes.insert(given.clone(), shape.clone());
                        }
                    }
                }
            }
            // A bare name standing for a record constant, resolved to
            // the record it names before anything is bound. Inside a
            // medium's own functions the gas data is written `data`
            // and handed whole to `h_T`: nothing folds a name that
            // means a record, so what would be bound is `data.Tlimit`
            // and its like, which reach the flat model with the
            // instance path on the front as `medium.data.Tlimit` and
            // are declared nowhere. Found where it is declared and
            // handed over in place of the name, the body reads
            // numbers instead of a path.
            let resolved = record_argument(class, registry, arg);
            let arg = resolved.as_ref().unwrap_or(arg);
            if bind_record_argument(class, input, arg, registry, bindings)? {
                // An empty argument is bound as the `fill` that says its
                // whole shape, not as `{}`: substituted into the body,
                // `{}` has no first element to read the rest of its
                // shape from, and a matrix of no rows went on to the
                // next body, and to `dgesvd`, as a vector.
                let whole = given_shapes
                    .get(&input.name)
                    .filter(|shape| shape.len() > 1 && shape.contains(&0));
                let bound = match (arg, whole) {
                    (Expr::Array(items), Some(shape)) if items.is_empty() => {
                        let mut args = vec![Expr::Number(0.0)];
                        args.extend(shape.iter().map(|length| Expr::Number(*length as f64)));
                        Expr::Call("fill".to_string(), args)
                    }
                    _ => arg.clone(),
                };
                bindings.insert(input.name.clone(), bound);
            }
            position += 1;
        }
    }

    Ok(())
}

/// Whether a record handed over by name is to be left whole, as it was
/// before this road: the switch that lets one binary give both numbers,
/// since two numbers are comparable only if the same binary produced
/// them.
fn named_records_off() -> bool {
    std::env::var_os("OXIDELICA_NO_NAMED_RECORDS").is_some()
}

/// An argument that names a record constant, as the record it names.
///
/// The name as written, and the tail of a name the instance prefix has
/// already been put on. The same call is reached both ways - once from
/// the body the medium wrote and once from the equation flattening
/// built out of it - and by the second time `data` has become
/// `medium.data`. A tail is only taken where what stands in front of
/// it is not a class, so this does not shorten a name that resolves on
/// its own.
fn record_argument(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    arg: &Expr,
) -> Option<Expr> {
    let Expr::Ref(named) = arg else {
        return None;
    };
    match named.rsplit_once('.') {
        None => bare_record_constant(registry, named)
            .or_else(|| enclosing_record_argument(registry, named)),
        Some((head, tail)) => match lookup(registry, head, &class.name, &class.imports).is_none() {
            true => bare_record_constant(registry, tail),
            false => None,
        },
    }
}

/// A bare name standing for a record constant of a package the calling
/// function is written inside, where no medium on the mark answers for
/// it.
///
/// Moist air writes `constant DataRecord steam = SingleGasesData.H2O`
/// beside its functions, and `h_pTX` hands `data = steam` to the ideal
/// gas enthalpy. Asked by its full name `Modelica.Media.Air.MoistAir.
/// h_pTX` there is no mark at all, so the medium road stayed silent,
/// the bare name was bound, and the body read `steam.R_s` out into a
/// flat model that declares no such thing. The packages the function
/// is written inside are where the language looks for the name, and
/// the first one declaring it as a constant is the one it means.
fn enclosing_record_argument(registry: &HashMap<&str, &ClassDef>, named: &str) -> Option<Expr> {
    if !enclosing_records_open() {
        return None;
    }
    let caller = Walking::caller()?;
    let mut prefix = caller.as_str();
    while let Some((outer, _)) = prefix.rsplit_once('.') {
        prefix = outer;
        let Some(owner) = registry.get(prefix) else {
            continue;
        };
        if owner.kind != ClassKind::Package {
            continue;
        }
        let Some(held) = with_inherited_components(owner, registry)
            .into_iter()
            .find(|c| c.name == named)
        else {
            continue;
        };
        if held.variability != Variability::Constant {
            return None;
        }
        // The constant is usually another record constant under a
        // second name - `steam = SingleGasesData.H2O` - and it is the
        // one named that holds the constructor.
        let whole = match &held.binding {
            Some(Expr::Ref(other)) if other.contains('.') => {
                let (path, member) = other.rsplit_once('.')?;
                let there = lookup(registry, path, &owner.name, &owner.imports)?;
                format!("{}.{member}", there.name)
            }
            _ => format!("{}.{}", owner.name, held.name),
        };
        // The constructor is written in the package that holds the
        // record constant, and its name is read there.
        let (home, _) = whole.rsplit_once('.')?;
        let home = registry.get(home)?;
        // Not from inside its own reading, for the reason the medium's
        // road gives: a binding whose function is handed the same name
        // asks the same question one storey down, for ever.
        if !record_readings_unguarded()
            && READING_RECORDS.with(|reading| reading.borrow().contains(&whole))
        {
            return None;
        }
        READING_RECORDS.with(|reading| reading.borrow_mut().push(whole.clone()));
        let _done = RecordRead;
        let built =
            constants::class_constant_array_at(registry, &whole, &home.name, &home.imports, 0)?;
        let Expr::Call(record, args) = &built else {
            return None;
        };
        let of = lookup(registry, record, &home.name, &home.imports)?;
        let mut fields = Vec::new();
        for field in &record_fields_of(registry, of, 0) {
            fields.push(args.iter().find_map(|arg| match arg {
                Expr::NamedArg(given, value) if given == field => Some((**value).clone()),
                _ => None,
            })?);
        }
        return Some(Expr::Array(fields));
    }
    None
}

/// Whether a bare record constant of an enclosing package is handed to
/// a function as the record it names. `OXIDELICA_NO_ENCLOSING_RECORDS`
/// closes the road, so that one binary gives both numbers.
fn enclosing_records_open() -> bool {
    std::env::var_os("OXIDELICA_NO_ENCLOSING_RECORDS").is_none()
}

/// A record handed as its numbers end to end, put back into its fields:
/// each array field takes as many places as it is long, read where the
/// function was written. Only where the list is flat, is longer than the
/// fields, and comes to exactly the laid-out length; anything else is
/// left as it was for the count below to refuse by name.
/// `OXIDELICA_NO_REGROUPED_RECORDS` leaves every list as it came.
fn regrouped_fields(
    class: &ClassDef,
    input: &Component,
    arg: &Expr,
    wanted: usize,
    registry: &HashMap<&str, &ClassDef>,
) -> Option<Expr> {
    let Expr::Array(items) = arg else {
        return None;
    };
    if items.len() <= wanted
        || items.iter().any(|item| matches!(item, Expr::Array(_)))
        || std::env::var_os("OXIDELICA_NO_REGROUPED_RECORDS").is_some()
    {
        return None;
    }
    let of = record_fields::record_input_class(registry, class, input)?;
    let laid =
        record_fields::handed_record_fields_in(registry, of, Some((&class.name, &class.imports)));
    if laid.len() != items.len() {
        return None;
    }
    let mut rest = items.iter();
    let mut out = Vec::with_capacity(wanted);
    for field in record_fields::record_components(registry, of, 0) {
        let taken = laid
            .iter()
            .filter(|name| {
                name.as_str() == field.name
                    || name
                        .strip_prefix(field.name.as_str())
                        .is_some_and(|tail| tail.starts_with('['))
            })
            .count();
        if taken == 0 {
            continue;
        }
        match field.dimensions.as_slice() {
            [] => out.push(rest.next()?.clone()),
            [_] => out.push(Expr::Array(rest.by_ref().take(taken).cloned().collect())),
            _ => return None,
        }
    }
    (out.len() == wanted && rest.next().is_none()).then_some(Expr::Array(out))
}

/// Bind what a record argument stands for, field by field, and say
/// whether the bare name is still to be bound to the whole of it.
///
/// A record input arrives as its fields, and the body reads them by
/// name: `c1.re` has to be bound, not `c1`.
///
/// An input declared an array of records is not that: the quasi-RMS of
/// a polyphase system takes `Complex u[:]`, and what arrives is three
/// phasors, not the two fields of one. Taken for fields, three phasors
/// were refused for being three where two were wanted; left whole, the
/// body reads `u[k].re` off them, which is what it was written to do.
fn bind_record_argument(
    class: &ClassDef,
    input: &Component,
    arg: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
) -> Result<bool, String> {
    let Some(fields) = record_fields::record_input_fields(registry, class, input)
        .filter(|_| input.dimensions.is_empty())
    else {
        return Ok(true);
    };
    // A record answered by a body the run walks arrives as its numbers
    // end to end, an array field element by element, and is taken back
    // into its fields here: the gas mixtures' `{p, T, X[6]}` is eight
    // places where three fields are read (`FlueGasSixComponents`).
    let regrouped;
    let arg = match regrouped_fields(class, input, arg, fields.len(), registry) {
        Some(grouped) => {
            regrouped = grouped;
            &regrouped
        }
        None => arg,
    };
    if let Expr::Array(items) = arg {
        if items.len() != fields.len() {
            return Err(format!(
                "function `{}` wants {} field(s) for `{}`, got {}{}",
                class.name,
                fields.len(),
                input.name,
                items.len(),
                statements::where_the_names_landed()
            ));
        }
        for (field, value) in fields.iter().zip(items) {
            let here = format!("{}.{field}", input.name);
            // A field that is itself an array is bound element by
            // element as well: the body of an orientation function
            // reads `R.T[1, 1]`, and the list bound to `R.T` whole is
            // not something a name with a subscript can be read off.
            by_element(&here, value, &mut Vec::new(), bindings);
            bindings.insert(here, value.clone());
        }
        // And the bare name, to the whole list - only where the body
        // hands a function over. That is the one road on which a
        // record travels whole: a call the compiler specializes rather
        // than inlines keeps the argument as it was written, and the
        // bare name has to mean the caller's record there. Everywhere
        // else a body reads a record field by field, and a name bound
        // to the whole list is a list where a number was wanted - a
        // one-field state written `{1}` was refused for exactly that.
        //
        // And where the body hands the record on whole to a call: the
        // bends of the standard library take their geometry and pass it
        // straight to `dp_curvedOverall_MFLOW`, which the run walks
        // rather than inlines. Left unbound, the bare name travelled to
        // the flat model as `geometry`, a name without the instance it
        // belongs to - which is a guess about who owns it, and one
        // nothing declares. Handed on as an argument, the whole list is
        // exactly what the callee takes.
        let hands_function = class.algorithm.iter().any(hands_a_function_over);
        let handed_on = hands_function
            || (records_handed_on_open()
                && class
                    .algorithm
                    .iter()
                    .any(|statement| hands_a_name_on(statement, &input.name)));
        // Handed on, the list says nothing of the record it was, and
        // the callee may take another record type with the same fields
        // in another order: `massFlowRate` of a bend takes the
        // `Fittings` geometry and hands it to the `Dissipation`
        // function, whose input declares its fields otherwise. So the
        // name is bound to the record built from the list, which says
        // whose order the list is in, wherever building it gives
        // exactly those fields back. Not where the body hands a
        // function over: the specialized copy takes the fields as the
        // list they came in, and a call of the record there is a
        // shape it does not read.
        if handed_on && !hands_function && std::env::var_os("OXIDELICA_RECORDS_BY_PLACE").is_none()
        {
            if let Some(of) = record_fields::record_input_class(registry, class, input) {
                // A constructor takes the fields a record may vary and
                // not its constants (12.6.1): `SpiceConstants` is all
                // constants, and built as a call it came out with none
                // of the twenty-one the Spice3 transistors read. So the
                // record is rebuilt only where every field is one a
                // constructor takes.
                let all_free = record_fields::record_components(registry, of, 0)
                    .iter()
                    .all(|field| field.variability != Variability::Constant);
                if all_free && super::arrays::rebuilt_as_written(registry, of, &fields) {
                    bindings.insert(
                        input.name.clone(),
                        Expr::Call(of.name.clone(), items.clone()),
                    );
                    return Ok(false);
                }
            }
        }
        return Ok(handed_on);
    }
    // A record handed over by name rather than written out is the
    // commoner way of it: the caller has the record as a variable and
    // passes it whole. Flattening has already taken that variable
    // apart, so its fields are there to be named one by one - and
    // binding the name alone would leave the body reading `p.V` with
    // nothing bound to it, which is a value gone missing rather than a
    // refusal.
    //
    // Only the fields that are single numbers. A field with dimensions
    // of its own - an orientation carries a three by three - has a
    // shape the caller knows and this does not, and binding a bare
    // name to it loses the shape and refuses the model further along.
    if let Expr::Ref(given) = arg {
        for field in record_fields::scalar_record_fields(registry, class, input) {
            bindings.insert(
                format!("{}.{field}", input.name),
                Expr::Ref(format!("{given}.{field}")),
            );
        }
        for (field, shape) in record_fields::shaped_record_fields(registry, class, input) {
            let here = format!("{}.{field}", input.name);
            let there = format!("{given}.{field}");
            for indices in index_tuples(&shape) {
                let source = Expr::Ref(element_name(&there, &indices));
                bindings.insert(element_name(&here, &indices), source);
            }
            bindings.insert(here, spread_out(&there, &shape, &mut Vec::new()));
        }
    }
    Ok(true)
}

thread_local! {
    /// The record constants being read by [`bare_record_constant`], so
    /// that a reading does not start again from inside itself.
    static READING_RECORDS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Takes the latest reading off the stack however it ends.
struct RecordRead;

impl Drop for RecordRead {
    fn drop(&mut self) {
        READING_RECORDS.with(|reading| {
            reading.borrow_mut().pop();
        });
    }
}

/// Whether a record constant may be read again from inside its own
/// reading, as it could before. `OXIDELICA_UNGUARDED_RECORD_READS` is
/// kept so that one binary can be measured against itself.
fn record_readings_unguarded() -> bool {
    std::env::var_os("OXIDELICA_UNGUARDED_RECORD_READS").is_some()
}

/// A bare name standing for a record constant, as the record it names.
///
/// Inside a medium's own functions the gas data is written `data`,
/// declared `constant DataRecord data` in the interface and given a
/// value by whichever medium extended it. A name that means a record
/// is neither a number nor a list, so the constant substitution passes
/// it by and it travels into the flat model with the instance path on
/// its front. Asked by its whole path the same record answers with the
/// constructor its binding comes to, so the package that declares the
/// name is found first and the dotted road taken from there.
fn bare_record_constant(registry: &HashMap<&str, &ClassDef>, named: &str) -> Option<Expr> {
    // The medium the call was made through is where the value stands:
    // the interface declares the name and leaves it empty. No mark, no
    // medium to ask - and that read excludes every model with no
    // medium in it, which is most of them.
    let under = asked_as_mark();
    if under.is_empty() {
        return None;
    }
    let medium = registry.get(under.as_str())?;
    let held = with_inherited_components(medium, registry)
        .into_iter()
        .find(|c| c.name == named && c.variability == Variability::Constant)?;
    // Not while the same record is already being read. Its binding
    // may call a function that is handed the same bare name, and
    // reading it again from there asked the same question one storey
    // down, for ever: the mixture gases' `T_hX` hands Brent's method
    // `data = data`, and the flue-gas example held a corpus pass on
    // one model for half an hour. Inside its own reading the name
    // answers what it answered before this road existed.
    let key = format!("{}.{}", medium.name, held.name);
    if !record_readings_unguarded()
        && READING_RECORDS.with(|reading| reading.borrow().contains(&key))
    {
        return None;
    }
    READING_RECORDS.with(|reading| reading.borrow_mut().push(key.clone()));
    let _done = RecordRead;
    let built =
        constants::class_constant_array_at(registry, &key, &medium.name, &medium.imports, 0)?;
    // What comes back is the constructor the binding names, whose
    // arguments are written by name and in whatever order the library
    // wrote them. The caller binds a record's fields by position, so
    // the constructor is read into the order the record declares -
    // and a field the constructor leaves out is one this cannot
    // answer for, which is a refusal rather than a guess.
    let Expr::Call(record, args) = &built else {
        return None;
    };
    let of = lookup(registry, record, &medium.name, &medium.imports)?;
    let declared = record_fields_of(registry, of, 0);
    let mut fields = Vec::new();
    for field in &declared {
        let value = args.iter().find_map(|arg| match arg {
            Expr::NamedArg(given, value) if given == field => Some((**value).clone()),
            _ => None,
        })?;
        fields.push(value);
    }
    Some(Expr::Array(fields))
}

/// Whether a record local's field given by the body's inputs is bound
/// to what the inputs were handed. `OXIDELICA_NO_RECORD_LOCALS_FROM_INPUTS`
/// binds numbers only, so that one binary gives both numbers.
fn record_locals_from_inputs_open() -> bool {
    std::env::var_os("OXIDELICA_NO_RECORD_LOCALS_FROM_INPUTS").is_none()
}

/// The records a body's operators can see: the caller's, and the
/// body's own inputs that were handed a record field by field.
///
/// Such an input is bound as `x.re` and `x.im` and never as `x`, so the
/// bare name stays the body's own when a statement is worked out. An
/// operator is chosen by the record its operand is, and `x` was asked
/// of the caller's table, which has never heard of it: `x / Complex(3,
/// 1)` took `x` for a number, built `Complex(x, 0)` from it, and the
/// input's name reached the flat model with no prefix and nothing
/// declaring it. Filed here, the operator's own body is reached and
/// `x` is written out as its fields, which the bindings then turn into
/// the caller's.
fn body_records_in_view(
    class: &ClassDef,
    inputs: &[&Component],
    bindings: &HashMap<String, Expr>,
    registry: &HashMap<&str, &ClassDef>,
) -> HashMap<String, String> {
    let mut in_view = super::statements::records_in_view();
    if std::env::var_os("OXIDELICA_NO_BODY_RECORDS").is_some() {
        return in_view;
    }
    for input in inputs {
        if !input.dimensions.is_empty() || bindings.contains_key(&input.name) {
            continue;
        }
        let field_prefix = format!("{}.", input.name);
        if !bindings.keys().any(|name| name.starts_with(&field_prefix)) {
            continue;
        }
        if let Some(of) = record_fields::record_input_class(registry, class, input) {
            records_below(&input.name, of, registry, &mut in_view);
            in_view.insert(input.name.clone(), of.name.clone());
        }
    }
    // A local record is the same kind of name: `z := Complex(3, 1); y
    // := x / z` binds `z.re` and `z.im`, and `z` itself was asked of
    // the caller's table as well.
    for local in &class.components {
        // A built-in type says no before a lookup is paid for: this is
        // asked of every local of every body worked out, and nearly all
        // of them are numbers.
        // An array of records is in view as well, under its own name:
        // `t[1] - Complex(x)` asks the table whether `t[1]` is a record,
        // and the answer comes from the declaration of `t`.
        if local.causality != Causality::None
            || (!local.dimensions.is_empty() && !record_array_locals_open())
            || matches!(
                local.type_name.as_str(),
                "Real" | "Integer" | "Boolean" | "String"
            )
        {
            continue;
        }
        if let Some(of) = local_record_remembered(registry, &local.type_name, class) {
            if local.dimensions.is_empty() {
                if let Some(held) = registry.get(of.as_str()) {
                    records_below(&local.name, held, registry, &mut in_view);
                }
            }
            in_view.insert(local.name.clone(), of);
        }
    }
    in_view
}

/// The records among the fields of `name`, filed under their own paths: a
/// body binds `h.k.a` and never `h.k`, as it does `h.k` and never `h`.
fn records_below(
    name: &str,
    of: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    in_view: &mut HashMap<String, String>,
) {
    if record_fields::nested_records_whole() {
        return;
    }
    for (path, held) in record_fields::nested(registry, of).iter() {
        in_view.insert(format!("{name}.{path}"), held.clone());
    }
}

thread_local! {
    /// Which record a body's local is of, by its type name and the
    /// class that wrote it, for as long as one registry stands - the
    /// refusals as well as the answers, since nearly every type asked
    /// about is not a record. Bounded by the declarations of the
    /// registry; cleared by `StandingNames` on both sides.
    pub(super) static LOCAL_RECORDS: RefCell<HashMap<(String, String), Option<String>>> =
        RefCell::new(HashMap::new());
}

/// The record a body's local of type `type_name` is, asked from the
/// class that declares it and remembered while the registry stands.
/// The answer depends on the type name, the class's own scope and
/// imports and the registry, and on nothing the call brings.
fn local_record_remembered(
    registry: &HashMap<&str, &ClassDef>,
    type_name: &str,
    class: &ClassDef,
) -> Option<String> {
    let ask = || {
        lookup(registry, type_name, &class.name, &class.imports)
            .filter(|of| of.kind == ClassKind::Record)
            .map(|of| of.name.clone())
    };
    if !super::lookup::REGISTRY_STANDS.with(|stands| stands.get())
        || std::env::var_os("OXIDELICA_NO_FUNCTION_RECORD_MEMORY").is_some()
    {
        return ask();
    }
    let key = (type_name.to_string(), class.name.clone());
    if let Some(told) = LOCAL_RECORDS.with(|held| held.borrow().get(&key).cloned()) {
        return told;
    }
    let found = ask();
    LOCAL_RECORDS.with(|held| held.borrow_mut().insert(key, found.clone()));
    found
}

/// The fields of a record-typed argument that are single numbers.
///
/// A field with dimensions is left out: what a caller handed over
/// knows its shape and a bare name written in its place does not, so
/// binding one would turn a matrix into something of no shape at all.
/// Those are still reached through the record's own name.
/// The fields a record local of a body is declared with, bound before
/// the body runs.
///
/// `Ideal id;` in a medium's function is a table of coefficients: the
/// record's declaration - or an `extends` modifying its base - gives
/// every field its value, and the body only reads `id.a[2]`. Nothing
/// bound those, so the read carried `id.a[2]` out of the body, where
/// no model declares it. A field is bound only where its value comes
/// to plain numbers, read against the fields before it, so `a[nc]`
/// takes its length from the `nc` the same record settled. A local
/// that has a value of its own, a field that is not a number, and a
/// name already bound are all left as they were.
/// Whether a local array of records is bound field by field and kept in
/// the view of records. `OXIDELICA_NO_RECORD_ARRAY_LOCALS` leaves it as
/// plain numbers, so that one binary gives both numbers.
fn record_array_locals_open() -> bool {
    std::env::var_os("OXIDELICA_NO_RECORD_ARRAY_LOCALS").is_none()
}

fn record_locals_as_declared(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
    sizes: &mut HashMap<String, Vec<i64>>,
) {
    if std::env::var_os("OXIDELICA_NO_RECORD_LOCALS").is_some() {
        return;
    }
    for local in &class.components {
        if local.causality != Causality::None
            || local.binding.is_some()
            || !local.dimensions.is_empty()
        {
            continue;
        }
        let Some(record) = lookup(registry, &local.type_name, &class.name, &class.imports)
            .filter(|of| of.kind == ClassKind::Record)
        else {
            continue;
        };
        if !record_fields::nested_records_whole() {
            nested_as_declared(
                &local.name,
                record,
                &local.modifiers,
                class,
                registry,
                bindings,
                0,
            );
        }
        let mut known: HashMap<String, f64> = HashMap::new();
        for field in record_fields::record_components(registry, record, 0) {
            let modified = local
                .modifiers
                .iter()
                .find(|(name, _)| name == &field.name)
                .map(|(_, value)| value.clone());
            let from_the_local = modified.is_some();
            let value = modified.or(field.binding.clone());
            let Some(value) = value else { continue };
            let whole = format!("{}.{}", local.name, field.name);
            if bindings.contains_key(&whole) {
                continue;
            }
            match field.dimensions.is_empty() {
                true => {
                    if let Some(number) = const_eval(&value, &known) {
                        known.insert(field.name.clone(), number);
                        bindings.insert(whole, Expr::Number(number));
                    } else if from_the_local && record_locals_from_inputs_open() {
                        // A local written `sat(psat = p, Tsat = 0)` is
                        // given its field by the body's own input, which
                        // is no number but is bound by now. Only where
                        // every name the value reads is one already
                        // bound: a name of the body not bound yet is a
                        // local, and its value is not known here.
                        let mut read = Vec::new();
                        value.collect_refs(&mut read);
                        if read.iter().all(|name| bindings.contains_key(*name)) {
                            let bound = substitute_refs(&value, bindings);
                            bindings.insert(whole, bound);
                        }
                    }
                }
                false => {
                    let Expr::Array(items) = &value else { continue };
                    let numbers: Option<Vec<f64>> =
                        items.iter().map(|item| const_eval(item, &known)).collect();
                    let Some(numbers) = numbers else { continue };
                    let declared: Option<Vec<f64>> = field
                        .dimensions
                        .iter()
                        .map(|length| const_eval(length, &known))
                        .collect();
                    if field.dimensions.len() != 1
                        || declared.is_some_and(|d| d[0] != numbers.len() as f64)
                    {
                        continue;
                    }
                    for (at, number) in numbers.iter().enumerate() {
                        bindings.insert(format!("{whole}[{}]", at + 1), Expr::Number(*number));
                    }
                    sizes.insert(whole, vec![numbers.len() as i64]);
                }
            }
        }
        // A local whose every field is bound by now is a record the
        // body may hand on whole - `bubbleEnthalpy(sat)` - and a call
        // left for the walk takes a record as its fields, in the order
        // the hand-over road writes them. Bound under the bare name
        // too, or `sat` left the body as a name nobody declares. Never
        // for a local the body writes to: bound whole before the body
        // runs, a later `sat.psat :=` would leave the whole standing at
        // the old value, and that is a wrong number.
        if record_locals_from_inputs_open()
            && !bindings.contains_key(&local.name)
            && !writes_to(&class.algorithm, &local.name)
        {
            let fields = record_fields::handed_record_fields(registry, record);
            let values: Option<Vec<Expr>> = fields
                .iter()
                .map(|field| bindings.get(&format!("{}.{field}", local.name)).cloned())
                .collect();
            if let Some(values) = values.filter(|values| !values.is_empty()) {
                bindings.insert(local.name.clone(), Expr::Array(values));
            }
        }
    }
}

/// Whether any statement of a body assigns `name` or a field of it.
pub(super) fn writes_to(body: &[Statement], name: &str) -> bool {
    let hit = |target: &str| {
        target == name
            || target
                .strip_prefix(name)
                .is_some_and(|rest| rest.starts_with('.') || rest.starts_with('['))
    };
    body.iter().any(|statement| match statement {
        Statement::Assign(target, _, _) => hit(target),
        Statement::TupleAssign(targets, _) => {
            targets.iter().flatten().any(|(target, _)| hit(target))
        }
        Statement::If(branches) | Statement::When(branches) => {
            branches.iter().any(|branch| writes_to(&branch.body, name))
        }
        Statement::For(_, _, inner) | Statement::While(_, inner) => writes_to(inner, name),
        // A call on its own has no outputs taken, and the rest write
        // nothing.
        Statement::Call(..) | Statement::Assert(..) | Statement::Break | Statement::Return => false,
    })
}

/// Every element of a value written out as a list, under the name it
/// is bound to: `e` bound to `{a, b}` also binds `e[1]` and `e[2]`,
/// which is how a name with a subscript is read.
fn by_element(name: &str, value: &Expr, so_far: &mut Vec<i64>, out: &mut HashMap<String, Expr>) {
    match value {
        Expr::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                so_far.push(index as i64 + 1);
                by_element(name, item, so_far, out);
                so_far.pop();
            }
        }
        one => {
            out.insert(element_name(name, so_far), one.clone());
        }
    }
}

/// A name of a given shape written out as the list of its elements:
/// `T` of three by three is three rows of three names. Written whole a
/// matrix is a list of lists, the way `T[1, :]` reads a row.
fn spread_out(name: &str, shape: &[i64], so_far: &mut Vec<i64>) -> Expr {
    let Some((&length, rest)) = shape.split_first() else {
        return Expr::Ref(element_name(name, so_far));
    };
    let mut items = Vec::new();
    for index in 1..=length {
        so_far.push(index);
        items.push(spread_out(name, rest, so_far));
        so_far.pop();
    }
    Expr::Array(items)
}

/// A function's components together with the ones it inherits.
///
/// `extends partialScalarFunction` is how the standard library says
/// "this takes a `u` and answers with a `y`", and a function written
/// that way declares only what it adds. The bases come first, in the
/// order they are extended, which is the order the language gives
/// their arguments.
/// Whether a call left standing is one the run can actually make.
///
/// The walk is handed a flat run of numbers and one length per
/// argument, so a scalar or a list of numbers arrives whole and a
/// matrix has nowhere to say where each row starts. Left standing all
/// the same, such a call flattens and then refuses a storey lower,
/// which is worse than the refusal it replaced.
pub(super) fn carried_by_the_run(arguments: &[Expr]) -> bool {
    arguments.iter().all(|argument| match argument {
        // A list of numbers, or rows of equal length: both are laid
        // out one element after another and both dimensions travel
        // with them.
        Expr::Array(items) => items.iter().all(|item| match item {
            Expr::Array(row) => match items.first() {
                Some(Expr::Array(first)) => {
                    row.len() == first.len() && row.iter().all(|one| !matches!(one, Expr::Array(_)))
                }
                _ => false,
            },
            _ => true,
        }),
        Expr::MatrixRows(_) | Expr::Range(..) | Expr::Comprehension(..) => false,
        _ => true,
    })
}

/// Each output of a body the run walks, as the places of the walk's
/// answer it reads: what a call left standing has to be indexed by,
/// since the run lays the answer out in the declared order and nothing
/// else says where each one is.
///
/// The walk lays its outputs end to end, an array output as its
/// elements, so a scalar after an array of two starts at place four
/// rather than two. A scalar output is one place; an array output of a
/// length the compiler can see is that many, written out as a list.
/// Counting one place per output was right only while every output
/// was a scalar, which `walkable` used to insist on.
pub(super) fn walked_outputs(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    standing: &Expr,
) -> Vec<(String, Expr)> {
    let place = |at: usize| {
        Expr::Index(
            std::sync::Arc::new(standing.clone()),
            vec![Expr::Number(at as f64)],
        )
    };
    // Under `OXIDELICA_NO_MIXED_ANSWERS` every output is one place, as
    // it was: `walkable` then lets no array through beside another
    // output, so the old count is the whole of the old behaviour.
    let length = |held: &Component| {
        super::carried::settled_length(held, class, registry)
            .filter(|_| std::env::var_os("OXIDELICA_NO_MIXED_ANSWERS").is_none())
    };
    let mut next = 1;
    with_inherited_components(class, registry)
        .into_iter()
        .filter(|held| held.causality == Causality::Output)
        .map(|held| {
            let spread = length(&held);
            let worth = match spread {
                Some(length) => Expr::Array((next..next + length).map(place).collect()),
                None => place(next),
            };
            next += spread.unwrap_or(1);
            (held.name, worth)
        })
        .collect()
}

/// Every component a function has, its bases' included.
///
/// The same gathering as [`function_components`] and kept as a name
/// of its own for the readers that mean "a function, whatever it
/// inherits" rather than "the declaration this call was bound
/// against" - the walk carrying bodies out to the run, and the
/// hand-over of a function as an argument. One gatherer either way:
/// two of them was how the sixteenth reader came to choose wrongly.
pub(super) fn with_inherited_components(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
) -> Vec<Component> {
    function_components(registry, class, 0)
}

/// Whether a statement hands a function over as an argument.
///
/// The compiler specializes the receiver of such a call rather than
/// inlining it, and a specialized call keeps its arguments as they
/// were written - so a record handed on there has to mean the
/// caller's record under its own bare name.
fn hands_a_function_over(statement: &Statement) -> bool {
    fn in_expr(expr: &Expr) -> bool {
        if let Expr::Call(head, _) = expr {
            if head == PARTIAL_CALL {
                return true;
            }
        }
        let mut found = false;
        expr.map_children(&mut |child| {
            found |= in_expr(child);
            child.clone()
        });
        found
    }
    let inner = |body: &[Statement]| body.iter().any(hands_a_function_over);
    let branches = |branches: &[StatementBranch]| {
        branches
            .iter()
            .any(|branch| branch.condition.as_ref().is_some_and(in_expr) || inner(&branch.body))
    };
    match statement {
        Statement::Assign(_, subscripts, value) => subscripts.iter().any(in_expr) || in_expr(value),
        Statement::TupleAssign(_, value) => in_expr(value),
        Statement::Assert(condition, _) => in_expr(condition),
        Statement::Call(_, args) => args.iter().any(in_expr),
        Statement::If(held) | Statement::When(held) => branches(held),
        Statement::For(_, range, body) => range.as_ref().is_some_and(in_expr) || inner(body),
        Statement::While(condition, body) => in_expr(condition) || inner(body),
        // Nothing here holds an expression a function could be handed
        // over in. Named rather than swept up, so a statement added to
        // the language has to be decided about here.
        Statement::Break | Statement::Return => false,
    }
}

/// Whether a record input handed on whole to a call is bound whole.
/// `OXIDELICA_NO_RECORDS_HANDED_ON` leaves it unbound, as it was, so
/// that one binary gives both numbers.
fn records_handed_on_open() -> bool {
    std::env::var_os("OXIDELICA_NO_RECORDS_HANDED_ON").is_none()
}

/// Whether a statement hands the bare name on, whole, as an argument of
/// a call - `m_flow := dp_curvedOverall_MFLOW(geometry, ...)` - rather
/// than reading a field of it.
fn hands_a_name_on(statement: &Statement, name: &str) -> bool {
    fn in_expr(expr: &Expr, name: &str) -> bool {
        if let Expr::Call(_, args) = expr {
            let bare = |arg: &Expr| match arg {
                Expr::NamedArg(_, value) => {
                    matches!(value.as_ref(), Expr::Ref(given) if given == name)
                }
                Expr::Ref(given) => given == name,
                _ => false,
            };
            if args.iter().any(bare) {
                return true;
            }
        }
        let mut found = false;
        expr.map_children(&mut |child| {
            found |= in_expr(child, name);
            child.clone()
        });
        found
    }
    let expr = |e: &Expr| in_expr(e, name);
    let inner = |body: &[Statement]| body.iter().any(|s| hands_a_name_on(s, name));
    let branches = |branches: &[StatementBranch]| {
        branches
            .iter()
            .any(|branch| branch.condition.as_ref().is_some_and(expr) || inner(&branch.body))
    };
    match statement {
        Statement::Assign(_, subscripts, value) => subscripts.iter().any(expr) || expr(value),
        Statement::TupleAssign(_, value) => expr(value),
        Statement::Assert(condition, _) => expr(condition),
        Statement::Call(_, args) => {
            args.iter().any(expr) || args.iter().any(|a| matches!(a, Expr::Ref(g) if g == name))
        }
        Statement::If(held) | Statement::When(held) => branches(held),
        Statement::For(_, range, body) => range.as_ref().is_some_and(expr) || inner(body),
        Statement::While(condition, body) => expr(condition) || inner(body),
        Statement::Break | Statement::Return => false,
    }
}

/// A record handed over inside another, bound whole by the call, bound by
/// its own fields: the body reads `s.k.b`, and `s.k` is in view as a record.
fn records_by_their_own_fields(
    class: &ClassDef,
    inputs: &[&Component],
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
) {
    if record_fields::nested_records_whole() {
        return;
    }
    for input in inputs {
        if !input.dimensions.is_empty() || is_primitive(&input.type_name) {
            continue;
        }
        let Some(of) = record_fields::record_input_class(registry, class, input) else {
            continue;
        };
        // The outer of two nested records stands first in the list.
        for (path, held) in record_fields::nested(registry, of).iter() {
            let whole = format!("{}.{path}", input.name);
            let Some(Expr::Array(items)) = bindings.get(&whole) else {
                continue;
            };
            let Some(held) = registry.get(held.as_str()) else {
                continue;
            };
            let fields = record_fields_of(registry, held, 0);
            if fields.is_empty() || fields.len() != items.len() {
                continue;
            }
            let items = items.clone();
            bindings.remove(&whole);
            for (field, item) in fields.iter().zip(items) {
                bindings.insert(format!("{whole}.{field}"), item);
            }
        }
    }
}

/// The values the declaration of a local gives the records inside it:
/// `N h(k(b = 8))`, `N h(k = E(1, 8))`, and what the record says of them
/// itself. `given` is read in the class `written_in`, and the
/// declarations of the record in the record.
fn nested_as_declared(
    under: &str,
    of: &ClassDef,
    given: &[(String, Expr)],
    written_in: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    bindings: &mut HashMap<String, Expr>,
    depth: usize,
) {
    if depth > 8 || record_fields::nested(registry, of).is_empty() && depth == 0 {
        return;
    }
    for field in record_fields::record_components(registry, of, 0) {
        if !field.dimensions.is_empty() {
            continue;
        }
        let member = format!("{under}.{}", field.name);
        let said = given.iter().find(|(name, _)| *name == field.name);
        let (value, writer) = match said {
            Some((_, value)) => (Some(value), written_in),
            None => (field.binding.as_ref().or(field.start.as_ref()), of),
        };
        let nested = (!is_primitive(&field.type_name))
            .then(|| lookup(registry, &field.type_name, &of.name, &of.imports))
            .flatten()
            .filter(|held| held.kind == ClassKind::Record);
        let Some(nested) = nested else {
            // The fields at the top are bound by the caller of this.
            let Some(value) = value.filter(|_| depth > 0) else {
                continue;
            };
            let value =
                substitute_class_constants(value, registry, &writer.name, &writer.imports, &[]);
            let mut read = Vec::new();
            value.collect_refs(&mut read);
            if !bindings.contains_key(&member)
                && read.iter().all(|name| bindings.contains_key(*name))
            {
                let value = substitute_refs(&value, bindings);
                let value = const_eval(&value, &HashMap::new()).map_or(value, Expr::Number);
                bindings.insert(member, value);
            }
            continue;
        };
        // What is said of the field from outside stands over what the
        // record says of it, and a value written whole over both.
        let prefix = format!("{}.", field.name);
        let mut below: Vec<(String, Expr)> = given
            .iter()
            .filter_map(|(name, value)| {
                Some((name.strip_prefix(&prefix)?.to_string(), value.clone()))
            })
            .collect();
        for (name, value) in &field.modifiers {
            if !below.iter().any(|(said, _)| said == name) {
                below.push((name.clone(), value.clone()));
            }
        }
        if let Some(Expr::Call(_, args)) = value {
            let fields = record_fields_of(registry, nested, 0);
            below = args
                .iter()
                .enumerate()
                .filter_map(|(at, arg)| match arg {
                    Expr::NamedArg(name, value) => Some((name.clone(), (**value).clone())),
                    _ => Some((fields.get(at)?.clone(), arg.clone())),
                })
                .collect();
            let constructed = matches!(value, Some(Expr::Call(called, _))
                if lookup(registry, called, &writer.name, &writer.imports)
                    .is_some_and(|called| called.name == nested.name));
            if !constructed {
                continue;
            }
        }
        nested_as_declared(
            &member,
            nested,
            &below,
            writer,
            registry,
            bindings,
            depth + 1,
        );
    }
}

#[cfg(test)]
mod least_squares {
    use super::*;

    fn a_function() -> ClassDef {
        crate::parse_file("function dgelsy_vec input Real A[:, :]; end dgelsy_vec;")
            .expect("parses")
            .remove(0)
    }

    /// The shapes a least-squares call is refused for, each of which
    /// the declaration rules out and meeting one means a shape was lost.
    #[test]
    fn a_fit_handed_a_shape_it_cannot_read_is_refused_by_name() {
        let class = a_function();
        let three = vec![
            Expr::Ref("A".into()),
            Expr::Ref("b".into()),
            Expr::Number(0.0),
        ];
        let (made, answers) = least_squares_call(&class, &three, &[vec![4, 2], vec![4], vec![]])
            .expect("a matrix and a side of its height");
        assert_eq!(answers, 6);
        let Expr::Call(called, given) = made else {
            panic!("a call")
        };
        assert_eq!(called, "dgelsy");
        assert_eq!(given.len(), 5);
        assert_eq!(given[0], Expr::Number(4.0));

        for (shapes, args) in [
            // A matrix that is not two-dimensional.
            (vec![vec![4], vec![4], vec![]], three.clone()),
            // A side of a height the matrix has not got.
            (vec![vec![4, 2], vec![3], vec![]], three.clone()),
            // No rows at all.
            (vec![vec![0, 2], vec![0], vec![]], three.clone()),
            // The condition number left to its default.
            (vec![vec![4, 2], vec![4]], three[..2].to_vec()),
        ] {
            let why = least_squares_call(&class, &args, &shapes).unwrap_err();
            assert!(why.contains("dgelsy_vec") && why.contains("shape"), "{why}");
        }
    }
}

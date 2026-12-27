//! Strings, settled before the run.
//!
//! A `String` has no value a step can carry: the arrays a solver works
//! on hold numbers, and nothing here needs a string to change while a
//! model runs - a string names a medium, a file, a message. So every
//! one of them is worked out at the end of flattening, and what it
//! leaves behind is a Boolean where it was compared and nothing at all
//! where it was declared.
//!
//! What that buys is the way strings are actually used in Modelica:
//! `parameter String medium = "water"` chosen at the top of a model and
//! read by an `if` further down. What it rules out is a string that
//! only a run could produce.

use super::*;

/// What a pass over the strings settled, for whoever comes after: the
/// text of every `String` name, and what every number-valued name is
/// worth. The tables want both - a file name is a string and a
/// smoothness a number.
pub(super) struct Settled {
    pub texts: HashMap<String, String>,
    pub numbers: HashMap<String, f64>,
}

/// Work out every string in the model and take it out of the equations.
pub(super) fn resolve_strings(model: &mut Model) -> Result<Settled, String> {
    let named: Vec<String> = model
        .components
        .iter()
        .filter(|component| component.type_name == "String")
        .map(|component| component.name.clone())
        .collect();
    // What a number-valued name is worth, so `String(x)` of a constant
    // or a parameter folds to its digits rather than staying an
    // unresolved call.
    let numbers: HashMap<String, f64> = model
        .components
        .iter()
        .filter(|c| {
            matches!(
                c.variability,
                Variability::Constant | Variability::Parameter
            )
        })
        .filter_map(|c| {
            let value = c.binding.as_ref().or(c.start.as_ref())?;
            Some((c.name.clone(), const_eval(value, &HashMap::new())?))
        })
        .collect();
    // A record's fields arrive as equations rather than bindings, so a
    // plain `name = number` is a value too.
    let mut numbers = numbers;
    for equation in &model.equations {
        if let (Expr::Ref(name), Some(value)) =
            (&equation.lhs, const_eval(&equation.rhs, &HashMap::new()))
        {
            numbers.entry(name.clone()).or_insert(value);
        }
    }
    // A parameter built on another settles a round later: a table
    // block's `shiftTime = startTime` is one name standing for
    // another. A round that settles nothing new is the end of it.
    loop {
        let mut moved = false;
        for component in &model.components {
            if numbers.contains_key(&component.name) {
                continue;
            }
            let Some(value) = component.binding.as_ref().or(component.start.as_ref()) else {
                continue;
            };
            if let Some(number) = const_eval(value, &numbers) {
                numbers.insert(component.name.clone(), number);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let values = settle(&named, model, &numbers)?;

    // A comparison of two strings is the one place a string reaches the
    // numbers, and it reaches them as a Boolean.
    for equation in model
        .equations
        .iter_mut()
        .chain(model.initial_equations.iter_mut())
    {
        equation.lhs = fold(&equation.lhs, &values, &numbers)?;
        equation.rhs = fold(&equation.rhs, &values, &numbers)?;
    }
    for clause in &mut model.when_clauses {
        for branch in &mut clause.branches {
            branch.condition = fold(&branch.condition, &values, &numbers)?;
            for action in &mut branch.actions {
                match action {
                    WhenAction::Assign(_, value)
                    | WhenAction::Reinit(_, value)
                    | WhenAction::TupleAssign(_, value) => {
                        *value = fold(value, &values, &numbers)?;
                    }
                    // A check made at the event may be written with a
                    // string the same way, and it is settled here.
                    WhenAction::Assert(condition, _) => {
                        *condition = fold(condition, &values, &numbers)?;
                    }
                    // A call on its own is taken apart while
                    // flattening and reaches no flat model.
                    WhenAction::Terminate(_) | WhenAction::Call(..) => {}
                    // Taken apart while flattening, so neither a loop
                    // nor a choice is left.
                    WhenAction::Loop(_) | WhenAction::Choice(_) => {}
                }
            }
        }
    }
    for (condition, _) in &mut model.asserts {
        *condition = fold(condition, &values, &numbers)?;
    }
    // A declaration's value reaches the strings too: the table blocks
    // decide from a file name whether they read a file at all. What
    // will not fold is left as it was - a declaration is not an
    // equation, and something further on may still make sense of it.
    for component in &mut model.components {
        if component.type_name == "String" {
            continue;
        }
        if let Some(binding) = &component.binding {
            let taken = branch_taken(binding, &values, &numbers);
            if let Ok(said) = fold(&taken, &values, &numbers) {
                component.binding = Some(said);
            }
        }
        if let Some(start) = &component.start {
            let taken = branch_taken(start, &values, &numbers);
            if let Ok(said) = fold(&taken, &values, &numbers) {
                component.start = Some(said);
            }
        }
    }
    // A run-time `if` keeps its conditions and branches of its own,
    // and a string chooses a branch as readily as a number does.
    for conditional in &mut model.conditional {
        for condition in &mut conditional.conditions {
            *condition = fold(condition, &values, &numbers)?;
        }
        for branch in &mut conditional.branches {
            for equation in branch {
                equation.lhs = fold(&equation.lhs, &values, &numbers)?;
                equation.rhs = fold(&equation.rhs, &values, &numbers)?;
            }
        }
    }

    // The declarations and their bindings go: nothing downstream has a
    // place to put them.
    model
        .equations
        .retain(|equation| !defines_a_string(&equation.lhs, &values));
    model
        .components
        .retain(|component| component.type_name != "String");
    // The strings just told several bindings what they are: a name
    // built on `Strings.length` of a file name is a number now, where
    // a round ago it was a standing call. The numbers were sown before
    // the strings had spoken, so they are sown again over what the
    // strings settled - a table's `if isCsvExt then ...` is judged
    // against this map, and a name missing from it leaves the `if`
    // whole and the table unread.
    loop {
        let mut moved = false;
        for component in &model.components {
            if numbers.contains_key(&component.name) {
                continue;
            }
            let Some(value) = component.binding.as_ref().or(component.start.as_ref()) else {
                continue;
            };
            let taken = branch_taken(value, &values, &numbers);
            let Ok(said) = fold(&taken, &values, &numbers) else {
                continue;
            };
            if let Some(number) = const_eval(&said, &numbers) {
                numbers.insert(component.name.clone(), number);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    Ok(Settled {
        texts: values,
        numbers,
    })
}

/// The text of every `String` component, worked out in dependency
/// order: one may be built from another.
fn settle(
    named: &[String],
    model: &Model,
    numbers: &HashMap<String, f64>,
) -> Result<HashMap<String, String>, String> {
    // A parameter or a constant keeps its binding on the declaration;
    // a plain variable's became an equation on the way here.
    let mut bindings: HashMap<&str, &Expr> = HashMap::new();
    for component in &model.components {
        if let (true, Some(binding)) = (component.type_name == "String", &component.binding) {
            bindings.insert(component.name.as_str(), binding);
        }
    }
    for equation in &model.equations {
        if let Expr::Ref(name) = &equation.lhs {
            if named.iter().any(|s| s == name) {
                bindings.insert(name.as_str(), &equation.rhs);
            }
        }
    }
    // The name of what is being simulated, for `getInstanceName`, and
    // in place before anything is worked out, since a binding may ask
    // for it. A `$` name cannot collide with anything a model writes.
    let mut values: HashMap<String, String> = HashMap::new();
    values.insert("$model".to_string(), model.name.clone());
    for _ in 0..=named.len() {
        let before = values.len();
        for name in named {
            if values.contains_key(name) {
                continue;
            }
            let Some(binding) = bindings.get(name.as_str()) else {
                continue;
            };
            if let Some(text) = text_of(binding, &values, numbers) {
                values.insert(name.clone(), text);
            }
        }
        if values.len() == before {
            break;
        }
    }
    if let Some(missing) = named.iter().find(|name| !values.contains_key(*name)) {
        return Err(match bindings.get(missing.as_str()) {
            Some(_) => format!(
                "`{missing}` is a String whose value is not settled before the run; \
                 a string may only be built from literals and other strings"
            ),
            None => format!("`{missing}` is a String with no value"),
        });
    }
    Ok(values)
}

/// A place in a text, which may itself be measured off one: the last
/// letter of `s` is `substring(s, length(s), length(s))`.
fn place_in_text(
    expr: &Expr,
    values: &HashMap<String, String>,
    numbers: &HashMap<String, f64>,
) -> Option<f64> {
    const_eval(expr, numbers).or_else(|| match files::off() {
        true => None,
        false => const_eval(&fold(expr, values, numbers).ok()?, numbers),
    })
}

/// What an expression comes to as text, if it comes to text at all.
pub(super) fn text_of(
    expr: &Expr,
    values: &HashMap<String, String>,
    numbers: &HashMap<String, f64>,
) -> Option<String> {
    match expr {
        Expr::Str(text) => Some(text.clone()),
        Expr::Ref(name) => values.get(name).cloned(),
        // `if layout == "Y3" or layout == "Y2" then "Y" else "D"`: a
        // choice between two strings on something already settled is
        // the string of the branch it takes. A condition that is not
        // settled leaves the string unknown, never a guess at a side.
        Expr::If(condition, then, otherwise)
            if std::env::var_os("OXIDELICA_NO_TEXT_IF").is_none() =>
        {
            let condition = fold(condition, values, numbers).ok()?;
            if const_eval(&condition, numbers)? != 0.0 {
                text_of(then, values, numbers)
            } else {
                text_of(otherwise, values, numbers)
            }
        }
        // `+` joins two strings, which is what Modelica spells it as.
        Expr::Bin(BinOp::Add, a, b) => {
            Some(text_of(a, values, numbers)? + &text_of(b, values, numbers)?)
        }
        // `getInstanceName()` is the simulated model's name with the
        // path of the instance that asked appended to it.
        Expr::Call(name, args) if name == "getInstanceName" => {
            let root = values.get("$model")?;
            Some(match args.first() {
                None => root.clone(),
                Some(Expr::Str(path)) if path.is_empty() => root.clone(),
                Some(Expr::Str(path)) => format!("{root}.{path}"),
                _ => return None,
            })
        }
        // A body written outside Modelica that this compiler answers
        // for itself: the call was left standing by the inliner, and
        // this is where the string ones are worked out.
        Expr::Call(name, args) if name == "ModelicaStrings_substring" && args.len() == 3 => {
            Some(external::substring(
                &text_of(&args[0], values, numbers)?,
                place_in_text(&args[1], values, numbers)?,
                place_in_text(&args[2], values, numbers)?,
            ))
        }
        // A line of a file, counted from one, and the working
        // directory: both written in C in the standard library, and
        // both things this compiler does in Rust wherever else it
        // reads a file. `readLine` says the empty string past the end,
        // which is what its `endOfFile` output is for - a caller that
        // wants the flag asks for it separately.
        Expr::Call(name, args)
            if name == "ModelicaInternal_readLine" && (args.len() == 2 || args.len() == 3) =>
        {
            let path = text_of(&args[0], values, numbers)?;
            let wanted = const_eval(&args[1], numbers)?.max(1.0) as usize;
            let held = std::fs::read_to_string(&path).ok()?;
            Some(held.lines().nth(wanted - 1).unwrap_or("").to_string())
        }
        // `readFile` answers with a vector of lines, one per line
        // `countLines` counts, and a caller reading one of them reads
        // it by place. The lines are the ones `readLine` gives, so
        // the three agree on every file.
        Expr::Index(whole, at) if at.len() == 1 && !external::file_counts_off() => match whole
            .as_ref()
        {
            Expr::Call(name, args) if name == "ModelicaInternal_readFile" && !args.is_empty() => {
                let path = text_of(&args[0], values, numbers)?;
                let wanted = const_eval(&at[0], numbers)?;
                if wanted < 1.0 || wanted.fract() != 0.0 {
                    return None;
                }
                let held = std::fs::read_to_string(&path).ok()?;
                held.lines().nth(wanted as usize - 1).map(str::to_string)
            }
            _ => None,
        },
        Expr::Call(name, args) if name == "ModelicaInternal_readFile" && !args.is_empty() => {
            let path = text_of(&args[0], values, numbers)?;
            std::fs::read_to_string(&path).ok()
        }
        // The string a quoted-string scan finds; its index is a number
        // and answered with the other scans.
        Expr::Call(name, args) if name == "ModelicaStrings_scanString" && args.len() == 2 => {
            let text = text_of(&args[0], values, numbers)?;
            Some(external::scan_string(&text, const_eval(&args[1], numbers)?)?.1)
        }
        Expr::Call(name, args) if name == "ModelicaStrings_scanIdentifier" && args.len() == 2 => {
            let text = text_of(&args[0], values, numbers)?;
            Some(external::scan_identifier(&text, const_eval(&args[1], numbers)?)?.1)
        }
        Expr::Call(name, args) if name == "ModelicaInternal_getcwd" && args.len() <= 1 => {
            files::started_in()
        }
        // `loadResource` turns a `modelica://Library/path` URI into
        // the file it names. A resource is next to the library it
        // belongs to, so the library directories in view are where it
        // is looked for; a URI naming a library nobody has says so by
        // answering with nothing, which is what a file name that
        // cannot be settled already means.
        // Written in the standard library as `fullPathName(uri)`, so
        // that is the name that arrives once the body is inlined.
        // Either is answered: a URI becomes the file it names, and an
        // ordinary path is already what it stands for.
        Expr::Call(name, args)
            if matches!(
                name.rsplit_once('.')
                    .map_or(name.as_str(), |(_, tail)| tail),
                "loadResource" | "ModelicaInternal_fullPathName"
            ) && args.len() == 1 =>
        {
            let uri = text_of(&args[0], values, numbers)?;
            Some(external::resource_named(&uri).unwrap_or(uri))
        }
        Expr::Call(name, args) if name == "String" && args.len() == 1 => {
            let number = const_eval(&args[0], numbers)?;
            Some(if number.fract() == 0.0 {
                format!("{number:.0}")
            } else {
                format!("{number}")
            })
        }
        _ => None,
    }
}

/// Take the branch of every `if` in a declaration's value that is
/// settled, and drop the others.
///
/// A branch nobody takes says nothing, strings included: a table block
/// asks about a file name only `if tableOnFile`, and where that is
/// false there is no file name to ask about - and nothing to refuse
/// for not being able to read one. Only a declaration's value is read
/// this way; an equation keeps the choice it wrote.
pub(super) fn branch_taken(
    expr: &Expr,
    values: &HashMap<String, String>,
    numbers: &HashMap<String, f64>,
) -> Expr {
    let recur = |e: &Expr| branch_taken(e, values, numbers);
    match expr {
        Expr::If(condition, then, otherwise) => {
            let settled = fold(&recur(condition), values, numbers)
                .ok()
                .and_then(|condition| const_eval(&condition, numbers));
            match settled {
                Some(truth) if truth != 0.0 => recur(then),
                Some(_) => recur(otherwise),
                None => Expr::If(
                    std::sync::Arc::new(recur(condition)),
                    std::sync::Arc::new(recur(then)),
                    std::sync::Arc::new(recur(otherwise)),
                ),
            }
        }
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner))),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::Rel(op, l, r) => Expr::Rel(
            *op,
            std::sync::Arc::new(recur(l)),
            std::sync::Arc::new(recur(r)),
        ),
        Expr::And(l, r) => Expr::And(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::Or(l, r) => Expr::Or(std::sync::Arc::new(recur(l)), std::sync::Arc::new(recur(r))),
        Expr::Call(name, args) => Expr::Call(name.clone(), args.iter().map(recur).collect()),
        other => other.clone(),
    }
}

/// Replace a comparison of two strings with what it comes to, and
/// refuse a string that is standing anywhere else.
pub(super) fn fold(
    expr: &Expr,
    values: &HashMap<String, String>,
    numbers: &HashMap<String, f64>,
) -> Result<Expr, String> {
    if let Expr::Rel(op, a, b) = expr {
        if let (Some(left), Some(right)) =
            (text_of(a, values, numbers), text_of(b, values, numbers))
        {
            // Every relational operator is defined on strings, and
            // defined as C's strcmp against zero - which is a
            // comparison of the bytes, and so is Rust's.
            return Ok(Expr::Bool(match op {
                RelOp::Lt => left < right,
                RelOp::Le => left <= right,
                RelOp::Gt => left > right,
                RelOp::Ge => left >= right,
                RelOp::Eq => left == right,
                RelOp::Ne => left != right,
            }));
        }
    }
    if let Some(text) = text_of(expr, values, numbers) {
        return Err(format!(
            "`{text}` is a String, and a String has no value an equation can hold"
        ));
    }
    // The same, where what an outside call comes to is a number: the
    // length of a string, or how two of them compare.
    if let Expr::Call(name, args) = expr {
        if let Some(number) = external::number_of(name, args, values, numbers) {
            return Ok(Expr::Number(number));
        }
    }
    let recur = |e: &Expr| fold(e, values, numbers);
    Ok(match expr {
        Expr::Number(_) | Expr::Bool(_) | Expr::Ref(_) | Expr::Time => expr.clone(),
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(recur(inner)?)),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(recur(inner)?)),
        Expr::Bin(op, l, r) => Expr::Bin(
            *op,
            std::sync::Arc::new(recur(l)?),
            std::sync::Arc::new(recur(r)?),
        ),
        Expr::Rel(op, l, r) => Expr::Rel(
            *op,
            std::sync::Arc::new(recur(l)?),
            std::sync::Arc::new(recur(r)?),
        ),
        Expr::And(l, r) => Expr::And(
            std::sync::Arc::new(recur(l)?),
            std::sync::Arc::new(recur(r)?),
        ),
        Expr::Or(l, r) => Expr::Or(
            std::sync::Arc::new(recur(l)?),
            std::sync::Arc::new(recur(r)?),
        ),
        Expr::If(c, a, b) => Expr::If(
            std::sync::Arc::new(recur(c)?),
            std::sync::Arc::new(recur(a)?),
            std::sync::Arc::new(recur(b)?),
        ),
        Expr::Call(name, args) => Expr::Call(
            name.clone(),
            args.iter().map(recur).collect::<Result<Vec<_>, _>>()?,
        ),
        Expr::Str(_) => unreachable!("a bare string was refused above"),
        // Everything else - arrays and their subscripts, ranges,
        // comprehensions, matrix rows, tuples, named arguments - is
        // resolved into scalars long before this pass runs, and a
        // string can only be scalar to begin with. Nothing inside one
        // of these can still be a string, so it is handed back whole.
        other => other.clone(),
    })
}

fn defines_a_string(lhs: &Expr, values: &HashMap<String, String>) -> bool {
    matches!(lhs, Expr::Ref(name) if values.contains_key(name))
}

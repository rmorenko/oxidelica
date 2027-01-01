//! An algorithm section run symbolically: each statement in turn,
//! with what it assigns kept as an expression rather than a number.
//!
//! What a body of a function comes to is worked out this way, and so
//! is the algorithm section of a model - the difference is only in
//! what stands unsettled at the end of it.
//!
//! Carved out of `algorithms` unchanged.

use super::shapes::*;
use super::*;
use std::cell::RefCell;

/// Symbolically execute an algorithm section.
///
/// `bindings` maps every variable the section has written to the
/// expression it now holds; reading a variable substitutes that
/// expression, which is what turns a sequence of assignments into one
/// expression per assigned variable. `assigned` collects the targets in
/// the order they were first written, so the equations a model gets out
/// of the section are in source order.
///
/// An `if` runs both ways: each branch is executed on its own copy of
/// the bindings and the results are merged into one `if` expression per
/// variable, with the value from before the statement as the fallback -
/// unless a branch holds `break` or `return`, in which case the
/// conditions must be decidable and only the taken branch runs.
/// A `for` is unrolled, its variable being a compile-time constant.
/// A `while` runs for real: its condition must be decidable each round,
/// and `fold` collapses the loop's assignments to numbers so the
/// expressions do not grow with the iteration count.
#[expect(clippy::too_many_arguments)]
pub(super) fn execute(
    statements: &[Statement],
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    asserts: &mut Vec<(Expr, String)>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    fold: bool,
) -> Result<Flow, String> {
    if depth > MAX_DEPTH {
        return Err(format!(
            "an algorithm {NO_BOTTOM}, nested deeper than the compiler follows"
        ));
    }
    let _files = files::Body::open();
    for (at, statement) in statements.iter().enumerate() {
        match statement {
            Statement::Assign(target, subscripts, value) => one_assignment(
                target,
                subscripts,
                value,
                bindings,
                assigned,
                consts,
                sizes,
                registry,
                scope,
                imports,
                depth,
                fold,
            )?,
            Statement::TupleAssign(targets, value) => {
                let value = sizes_of_the_empty(value, bindings, sizes);
                let value = substitute_refs(&value, bindings);
                let Expr::Call(name, raw_args) = &value else {
                    return Err(
                        "the right side of a tuple assignment must be a function call".into(),
                    );
                };
                let function = lookup(registry, name, scope, imports)
                    .filter(|c| c.kind == ClassKind::Function)
                    .ok_or_else(|| {
                        format!("`{name}` is not a function, so it cannot fill a tuple")
                    })?;
                let no_loop_vars = HashMap::new();
                let shapes = Shapes {
                    sizes,
                    loop_vars: &no_loop_vars,
                    consts,
                    records: no_records(),
                };
                let values = raw_args
                    .iter()
                    .map(|arg| expand(arg, &shapes, registry, scope, imports, depth + 1))
                    .collect::<Result<Vec<_>, String>>()?;
                let mut argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
                // An empty argument expands to `[0]` whatever its shape;
                // the `fill` it was written back as says every axis.
                for (shape, arg) in argument_shapes.iter_mut().zip(raw_args.iter()) {
                    if shape.as_slice() == [0] {
                        if let Some(whole) = super::arrays::empty_shape_stated(arg, &shapes) {
                            *shape = whole;
                        }
                    }
                }
                let arguments: Vec<Expr> = values
                    .into_iter()
                    .map(|value| substitute_refs(&value.into_expr(), bindings))
                    .collect();
                let asked = inlining::AskedAs::of_a_tuple(name, function, registry, scope, imports);
                let attempt = inlining::inline_function_outputs(
                    function,
                    &arguments,
                    &argument_shapes,
                    consts,
                    registry,
                    depth + 1,
                );
                // A tuple whose body holds a loop the compiler cannot
                // unroll takes what the walk answers with instead:
                // `f(...)[k]` for the k-th output. Only that refusal,
                // and only where the run can carry the arguments -
                // measured the wide way first, and letting a body that
                // merely nests deeply go to the walk cost forty-seven
                // models that inline perfectly well.
                let outputs = match attempt {
                    Ok(outputs) => outputs,
                    Err(why)
                        if why.starts_with(algorithms::UNDECIDABLE_LOOP)
                            && carried::walkable(function, registry).is_ok()
                            && inlining::carried_by_the_run(&arguments)
                            // A body reading a table is the case this
                            // door was opened for, and a table is what
                            // no inlining could have folded anyway.
                            // Without that much, a body that merely
                            // nests deeply goes to the walk and the
                            // corpus pays for it.
                            && arguments
                                .iter()
                                .any(|argument| matches!(argument, Expr::Array(_))) =>
                    {
                        // What such a call was handed has to reach the
                        // run whole: a table is rows, and nothing else
                        // in the name layer carries one.
                        super::names::stands_for_the_run(name, scope);
                        super::names::stands_for_the_run(&function.name, scope);
                        // By the name the registry knows it: the run looks a
                        // body up by its full path, and what was written here
                        // is whatever the call site spelled.
                        let standing = inlining::standing_for_a_tuple(function, &arguments, registry, scope)?;
                        inlining::walked_outputs(function, registry, &standing)
                    }
                    Err(why) => {
                        inlining::outputs_of_the_road_taken(why, function, &arguments, registry, scope)?
                    }
                };
                drop(asked);
                if targets.len() > outputs.len() {
                    return Err(format!(
                        "`{name}` has {} output(s) for {} target(s)",
                        outputs.len(),
                        targets.len()
                    ));
                }
                // The names the call's value held once the bindings were
                // in are settled; anything else in an output is a name
                // the inlining made from the caller's spelling - `q.b`
                // out of a local record `q` handed whole - and may be
                // bound by an earlier statement, exactly as after the
                // expansion of an assignment of one target.
                let mut settled: HashSet<String> = HashSet::new();
                super::algorithms::walk_expr(&value, &mut |node| {
                    if let Expr::Ref(name) = node {
                        settled.insert(name.clone());
                    }
                });
                let rebind = !tuple_outputs_unbound();
                for (slot, (_, output)) in targets.iter().zip(outputs) {
                    let Some((target, subscripts)) = slot else { continue };
                    let output = match rebind {
                        true => substitute_refs_but(&output, bindings, &settled),
                        false => output,
                    };
                    if !subscripts.is_empty() {
                        return Err(format!(
                            "`{target}` takes part of an array from a call filling several \
                             targets, which is more than this compiler does"
                        ));
                    }
                    // A record filled from a tuple - `(token, i) :=
                    // scanToken(...)` - is taken apart into its fields,
                    // as a record assigned whole is: kept under its own
                    // name it answers nothing when the body goes on to
                    // ask for `token.string`, and the check reading it
                    // was left with a bare name nobody had settled.
                    if std::env::var_os("OXIDELICA_NO_TUPLE_RECORD_SPLIT").is_none() {
                        if let (Some(fields), Expr::Array(items)) = (
                            record_fields_named(target, registry, scope, imports),
                            &output,
                        ) {
                            if items.len() == fields.len() {
                                bindings.remove(target);
                                for (field, item) in fields.into_iter().zip(items.iter()) {
                                    let member = format!("{target}.{field}");
                                    bind_member(member, item, bindings, assigned, registry, scope, imports);
                                }
                                continue;
                            }
                        }
                    }
                    if !assigned.contains(target) {
                        assigned.push(target.clone());
                    }
                    bindings.insert(target.clone(), output);
                }
            }
            Statement::If(branches) => {
                if let Some(flow) = one_if_statement(
                    branches,
                    &statements[at + 1..],
                    bindings,
                    assigned,
                    asserts,
                    consts,
                    sizes,
                    registry,
                    scope,
                    imports,
                    depth,
                    fold,
                )? {
                    return Ok(flow);
                }
            }
            // A check written where the statements are, carried out
            // to the model with whatever the section has assigned so
            // far already substituted into it.
            Statement::Assert(condition, message) => {
                // The check is worked out here, where the names it was
                // written with mean what they meant to whoever wrote
                // them: a body that says `length(n)` with `length`
                // imported is asking for that function, and the place
                // the check ends up has never heard of the import.
                let condition = substitute_class_constants(condition, registry, scope, imports, &bound_names(condition, bindings, registry, scope));
                let condition = substitute_refs(&condition, bindings);
                let no_loop_vars = HashMap::new();
                // With the records in view, as an assignment has them:
                // `assert(ref == res, ...)` of two local records is the
                // record's own `'=='`, and with no table it was a
                // comparison of two numbers named `ref` and `res`,
                // which reached the run as names nothing declares.
                let in_view = match std::env::var_os("OXIDELICA_NO_ASSERT_RECORDS") {
                    Some(_) => HashMap::new(),
                    None => records_in_view(),
                };
                let shapes = Shapes {
                    sizes,
                    loop_vars: &no_loop_vars,
                    consts,
                    records: &in_view,
                };
                let condition = expand(&condition, &shapes, registry, scope, imports, depth + 1)?
                    .into_expr();
                // The message is read for its text here and not at
                // parse time. `assert(p >= p_sat, message)` names an
                // input of the body, and only here, with the
                // arguments substituted, is there any text to read:
                // asked earlier, the message is a `?` and the refusal
                // names nothing.
                let message = substitute_refs(message, bindings);
                asserts.push((
                    substitute_refs(&condition, bindings),
                    crate::parser::statements::message_text(&message),
                ));
            }
            // A call on its own: nothing takes its outputs, so what it
            // was written for is the checks its body makes, and those
            // join the section's.
            Statement::Call(name, args) => {
                let called = lookup(registry, name, scope, imports)
                    .filter(|c| c.kind == ClassKind::Function)
                    .ok_or_else(|| format!("`{name}` is not a function"))?;
                // The constants of the scope are put in where the call is
                // written, as they are in an assignment's value. Handed on
                // as a name, `save(h = save.H.b)` asked the body below to
                // place a path only this one can: its conditions stayed
                // open and its checks read a variable nobody declares.
                let args: &Vec<Expr> = &match call_constants_open() {
                    true => args
                        .iter()
                        .map(|arg| substitute_class_constants(arg, registry, scope, imports, &bound_names(arg, bindings, registry, scope)))
                        .collect(),
                    false => args.clone(),
                };
                let no_loop_vars = HashMap::new();
                let shapes = Shapes {
                    sizes,
                    loop_vars: &no_loop_vars,
                    consts,
                    records: no_records(),
                };
                // The bindings go in before the array layer reads the
                // arguments, the way an assignment's value is read: a
                // call answered by a body written here - a norm through
                // a decomposition - is laid out there in the names it
                // was handed, and a local array of the body named
                // after that is a name nothing else knows.
                // A scalar String input has no array structure for the
                // array layer to keep, and what such an argument nearly
                // always is - the message of `Streams.error`, built of
                // `String(index)` and `repeat(n, " ")` - is read for its
                // text alone. Sent through the layer it spends depth on
                // every storey of the message, and a scan called from a
                // loop inside a block ran out of it there: the call was
                // left standing and the number it read was lost. So
                // where the layer gives up on depth over such an input,
                // the text is handed on as written; anything the layer
                // does answer is taken from it exactly as before.
                let inputs: Vec<Component> = match string_args_open() {
                    true => inlining::function_components(registry, called, 0)
                        .into_iter()
                        .filter(|c| c.causality == Causality::Input)
                        .collect(),
                    false => Vec::new(),
                };
                let is_text = |place: usize, arg: &Expr| {
                    let input = match arg {
                        Expr::NamedArg(n, _) => inputs.iter().find(|c| c.name == *n),
                        _ => inputs.get(place),
                    };
                    input.is_some_and(|c| c.type_name == "String" && c.dimensions.is_empty())
                };
                let values = args
                    .iter()
                    .enumerate()
                    .map(|(place, arg)| match statement_args_late() {
                        true => expand(arg, &shapes, registry, scope, imports, depth + 1),
                        false => expand(
                            &substitute_refs(&sizes_of_the_empty(arg, bindings, shapes.sizes), bindings),
                            &shapes,
                            registry,
                            scope,
                            imports,
                            depth + 1,
                        ),
                    }
                    .or_else(|why| match why.contains(NO_BOTTOM) && is_text(place, arg) {
                        true => Ok(Value::Scalar(substitute_refs(arg, bindings))),
                        false => Err(why),
                    }))
                    .collect::<Result<Vec<_>, String>>()?;
                let mut argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
                // An empty argument expands to `[0]` whatever its shape;
                // a name bound to one still has it in the table.
                for (shape, arg) in argument_shapes.iter_mut().zip(args.iter()) {
                    if shape.as_slice() == [0] {
                        let written = sizes_of_the_empty(arg, bindings, shapes.sizes);
                        if let Some(whole) = super::arrays::empty_shape_stated(&written, &shapes) {
                            *shape = whole;
                        }
                    }
                }
                let arguments: Vec<Expr> = values
                    .into_iter()
                    .map(|value| substitute_refs(&value.into_expr(), bindings))
                    .collect();
                let checks = inlining::inline_function_checks(
                    called,
                    &arguments,
                    &argument_shapes,
                    consts,
                    registry,
                    depth + 1,
                )?;
                asserts.extend(checks);
            }
            Statement::For(variable, range, body) => {
                let values = match range {
                    Some(range) => {
                        // A range may count a package's constant: the
                        // trace substance sensor walks `1:Medium.nC` in
                        // its initial algorithm. The conditions and the
                        // values of a statement already have the
                        // constants of their scope put in; the range did
                        // not, and every such sensor was refused for a
                        // trip count the compiler had in hand.
                        let range = match loop_constants_open() {
                            true => substitute_class_constants(range, registry, scope, imports, &bound_names(range, bindings, registry, scope)),
                            false => range.clone(),
                        };
                        let expr = substitute_refs(&range, bindings);
                        // Through the array layer first, so a range
                        // written `1:size(v, 1)` is a list of numbers by
                        // the time it is asked to be constant - and so
                        // that `{1, 3, 5}` and the name of an array come
                        // out as the same kind of list.
                        let no_loop_vars = HashMap::new();
                        let spread = expand(
                            &expr,
                            &Shapes {
                                sizes,
                                loop_vars: &no_loop_vars,
                                consts,
                                records: no_records(),
                            },
                            registry,
                            scope,
                            imports,
                            depth + 1,
                        )?;
                        loop_values(&spread, consts, variable)?
                    }
                    None => implied_statement_range(body, variable, sizes)?,
                };
                // What stood under the loop's name outside of it: hidden
                // while the loop runs, and there again after (11.2.2).
                let hidden = match super::names::loops_take_the_name() {
                    true => None,
                    false => bindings.get(variable).cloned(),
                };
                let was_assigned = assigned.contains(variable);
                // A loop left by a `break` the compiler cannot decide is
                // run a second time with a flag that remembers the
                // leaving - but only where the plain run refused, so a
                // loop that was written out before is written out the
                // same way now. Not in a function body: a body that
                // leaves on a condition only the run knows is walked
                // by the run, and that road stands as it was.
                let may_leave = loop_exit_open() && !in_function_body() && breaks_here(body);
                let before = may_leave.then(|| {
                    (
                        bindings.clone(),
                        assigned.clone(),
                        asserts.len(),
                        algorithms::checks_mark(),
                        files::mark(),
                    )
                });
                let plain = unrolled(
                    variable, &values, body, bindings, assigned, asserts, consts, sizes, registry,
                    scope, imports, depth, fold,
                );
                let flow = match (plain, before) {
                    (Err(why), Some((b, a, mark, checks, files)))
                        if why.contains(UNDECIDABLE_LEAVING) =>
                    {
                        *bindings = b;
                        *assigned = a;
                        asserts.truncate(mark);
                        algorithms::checks_rewind(checks);
                        files::put_back(files);
                        let _after = Afterwards::holding(&statements[at + 1..]);
                        let _again = Afterwards::holding(body);
                        unrolled_with_exit(
                            variable, &values, body, bindings, assigned, asserts, consts, sizes,
                            registry, scope, imports, depth, fold,
                        )?
                    }
                    (plain, _) => plain?,
                };
                match hidden {
                    Some(outer) => {
                        bindings.insert(variable.clone(), outer);
                        if !was_assigned {
                            assigned.retain(|name| name != variable);
                        }
                    }
                    None => {
                        bindings.remove(variable);
                        assigned.retain(|name| name != variable);
                    }
                }
                if flow == Flow::Return {
                    return Ok(Flow::Return);
                }
            }
            Statement::While(condition, body) => {
                let mut rounds = 0;
                let condition = &condition_as_written(condition, bindings, registry, scope, imports);
                loop {
                    let now = substitute_refs(condition, bindings);
                    let truth = settled_condition(
                        &now, bindings, consts, sizes, registry, scope, imports, depth,
                    )
                    .ok_or_else(|| {
                        format!(
                            "{UNDECIDABLE_LOOP}: a `while` here is unrolled, so the trip \
                             count cannot depend on a simulated variable"
                        )
                    })?;
                    if truth == 0.0 {
                        break;
                    }
                    rounds += 1;
                    if rounds > MAX_WHILE_ROUNDS {
                        return Err(format!(
                            "a `while` did not finish within {MAX_WHILE_ROUNDS} rounds"
                        ));
                    }
                    let flow = execute(
                        body,
                        bindings,
                        assigned,
                        asserts,
                        consts,
                        sizes,
                        registry,
                        scope,
                        imports,
                        depth + 1,
                        true,
                    )?;
                    match flow {
                        Flow::Normal => {}
                        Flow::Break => break,
                        Flow::Return => return Ok(Flow::Return),
                    }
                }
            }
            Statement::Break => return Ok(Flow::Break),
            Statement::Return => return Ok(Flow::Return),
            // A `when` is lifted out of the section before the rest of
            // it is executed, so nothing should arrive here.
            Statement::When(_) => {
                return Err("a `when` may sit at the top of a model's algorithm section, not inside an `if`, a loop or a function".to_string())
            }
        }
    }
    Ok(Flow::Normal)
}

/// A `for` unrolled round by round, a `break` ending it where the
/// condition above the `break` is one the compiler can decide.
///
/// `Flow::Return` where the body left the function, `Flow::Normal`
/// otherwise: the loop consumes its own `break`.
#[expect(clippy::too_many_arguments)]
fn unrolled(
    variable: &str,
    values: &[f64],
    body: &[Statement],
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    asserts: &mut Vec<(Expr, String)>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    fold: bool,
) -> Result<Flow, String> {
    for &index in values {
        bindings.insert(variable.to_string(), Expr::Number(index));
        match execute(
            body,
            bindings,
            assigned,
            asserts,
            consts,
            sizes,
            registry,
            scope,
            imports,
            depth + 1,
            fold,
        )? {
            Flow::Normal => {}
            Flow::Break => break,
            Flow::Return => return Ok(Flow::Return),
        }
    }
    Ok(Flow::Normal)
}

/// A `for` unrolled with a flag that remembers whether it was left.
///
/// Unrolling writes each round out after the one before, and a `break`
/// whose condition only the run can settle leaves nothing to stop the
/// later rounds with. So the `break` becomes the flag going up, what
/// follows it in the round is guarded by the flag being down, and so
/// is every later round. Each assignment behind the flag then comes out
/// as a choice between the value it writes and the value standing - the
/// same choice an `if` on an undecidable condition already makes.
///
/// The flag is carried as `standing or raised this round`, not as the
/// `if` the merge writes: that `if` names the standing flag twice, and
/// a flag named twice a round is a value that doubles with every round.
#[expect(clippy::too_many_arguments)]
fn unrolled_with_exit(
    variable: &str,
    values: &[f64],
    body: &[Statement],
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    asserts: &mut Vec<(Expr, String)>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    fold: bool,
) -> Result<Flow, String> {
    // A name no model can write, one per nesting, so a loop inside a
    // loop has its own.
    let flag = format!("$left{depth}");
    let flagged = exit_flagged(body, &flag);
    let lower = Statement::Assign(flag.clone(), vec![], Expr::Bool(false));
    let mut round = vec![lower];
    round.extend(flagged.iter().cloned());
    let guarded = [Statement::If(vec![StatementBranch {
        condition: Some(Expr::Not(std::sync::Arc::new(Expr::Ref(flag.clone())))),
        body: round,
    }])];
    bindings.insert(flag.clone(), Expr::Bool(false));
    let mut flow = Flow::Normal;
    for &index in values {
        bindings.insert(variable.to_string(), Expr::Number(index));
        let standing = bindings.get(&flag).cloned().unwrap_or(Expr::Bool(false));
        let settled = settled_condition(
            &standing, bindings, consts, sizes, registry, scope, imports, depth,
        );
        let this_round: &[Statement] = match settled {
            Some(left) if left != 0.0 => break,
            Some(_) => &flagged,
            None => &guarded,
        };
        let done = execute(
            this_round,
            bindings,
            assigned,
            asserts,
            consts,
            sizes,
            registry,
            scope,
            imports,
            depth + 1,
            fold,
        )?;
        if settled.is_none() {
            if let Some(Expr::If(_, raised, otherwise)) = bindings.get(&flag) {
                if **otherwise == standing {
                    let carried = Expr::Or(std::sync::Arc::new(standing), raised.clone());
                    bindings.insert(flag.clone(), carried);
                }
            }
        }
        if done == Flow::Return {
            flow = Flow::Return;
            break;
        }
    }
    bindings.remove(&flag);
    assigned.retain(|name| *name != flag);
    Ok(flow)
}

/// The body of a loop with its own `break`s turned into a flag going
/// up, and whatever follows a statement that may raise it guarded by
/// the flag being down. A loop inside is left alone: its `break`s are
/// its own.
fn exit_flagged(statements: &[Statement], flag: &str) -> Vec<Statement> {
    let mut out = Vec::new();
    for (at, statement) in statements.iter().enumerate() {
        match statement {
            Statement::Break => {
                out.push(Statement::Assign(
                    flag.to_string(),
                    vec![],
                    Expr::Bool(true),
                ));
                return out;
            }
            Statement::If(branches) if branches.iter().any(|b| breaks_here(&b.body)) => {
                out.push(Statement::If(
                    branches
                        .iter()
                        .map(|branch| StatementBranch {
                            condition: branch.condition.clone(),
                            body: exit_flagged(&branch.body, flag),
                        })
                        .collect(),
                ));
                let rest = exit_flagged(&statements[at + 1..], flag);
                if !rest.is_empty() {
                    out.push(Statement::If(vec![StatementBranch {
                        condition: Some(Expr::Not(std::sync::Arc::new(Expr::Ref(
                            flag.to_string(),
                        )))),
                        body: rest,
                    }]));
                }
                return out;
            }
            other => out.push(other.clone()),
        }
    }
    out
}

/// Whether statements hold a `break` that leaves the loop they stand
/// in, rather than one inside a loop of their own.
fn breaks_here(statements: &[Statement]) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Break => true,
        Statement::If(branches) => branches.iter().any(|b| breaks_here(&b.body)),
        _ => false,
    })
}

/// Whether the statements being worked out are a function's body.
fn in_function_body() -> bool {
    OUTPUTS.with(|held| !held.borrow().is_empty())
}

/// An assignment to one element at a place only the run can settle,
/// written out as one guarded write per element it may name.
///
/// Only in the algorithm of a model, where the array is the model's
/// own and its length is declared: a function's array is a local the
/// inlining lays out, and a refusal there stays what it was. Every
/// subscript has to name one place rather than a run, and the
/// subscripts the compiler can settle stay the numbers they come to.
/// `OXIDELICA_NO_RUN_TIME_PLACE` keeps the refusal.
#[expect(clippy::too_many_arguments)]
fn written_at_run_time(
    target: &str,
    subscripts: &[Expr],
    value: &Expr,
    bindings: &HashMap<String, Expr>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Option<Vec<Statement>>, String> {
    if subscripts.is_empty()
        || in_function_body()
        || std::env::var_os("OXIDELICA_NO_RUN_TIME_PLACE").is_some()
    {
        return Ok(None);
    }
    let Some(shape) = sizes
        .get(target)
        .filter(|shape| shape.len() == subscripts.len())
    else {
        return Ok(None);
    };
    // The places the run settles, each with every number it may come
    // to. A run of places - `mem[addr, 1:n]` - and a place the
    // compiler sees stay as they were written: the write below says
    // what they come to.
    let mut open: Vec<(usize, Expr, i64)> = Vec::new();
    for (at, (subscript, &length)) in subscripts.iter().zip(shape).enumerate() {
        if matches!(
            subscript,
            Expr::Range(..) | Expr::ColonSubscript | Expr::EndSubscript
        ) {
            continue;
        }
        let resolved = substitute_class_constants(
            subscript,
            registry,
            scope,
            imports,
            &bound_names(subscript, bindings, registry, scope),
        );
        let settled = algorithms::settled_in_body(
            &resolved, bindings, consts, sizes, registry, scope, imports, depth,
        );
        if settled.is_none() {
            if length < 1 {
                return Ok(None);
            }
            open.push((at, resolved, length));
        }
    }
    if open.is_empty() {
        return Ok(None);
    }
    // Whether every place is one element, so that what an element not
    // named keeps can be written out element by element.
    let single = open.len()
        == subscripts
            .iter()
            .filter(|s| {
                !matches!(
                    s,
                    Expr::Range(..) | Expr::ColonSubscript | Expr::EndSubscript
                )
            })
            .count();
    let mut chosen: Vec<Vec<i64>> = vec![Vec::new()];
    for (_, _, length) in &open {
        chosen = chosen
            .iter()
            .flat_map(|so_far| {
                (1..=*length).map(move |at| {
                    let mut with = so_far.clone();
                    with.push(at);
                    with
                })
            })
            .collect();
    }
    let mut written = Vec::new();
    for numbers in chosen {
        let condition = open
            .iter()
            .zip(&numbers)
            .map(|((_, place, _), at)| {
                Expr::Rel(
                    RelOp::Eq,
                    std::sync::Arc::new(place.clone()),
                    std::sync::Arc::new(Expr::Number(*at as f64)),
                )
            })
            .reduce(|a, b| Expr::And(std::sync::Arc::new(a), std::sync::Arc::new(b)))
            .expect("one place at least is open");
        let mut place: Vec<Expr> = subscripts.to_vec();
        for ((at, _, _), number) in open.iter().zip(&numbers) {
            place[*at] = Expr::Number(*number as f64);
        }
        let mut branches = vec![StatementBranch {
            condition: Some(condition),
            body: vec![Statement::Assign(
                target.to_string(),
                place.clone(),
                value.clone(),
            )],
        }];
        // An element the subscript does not name keeps what it held:
        // what an earlier statement of the section wrote, which the
        // merge reads on its own, or else at an event what it held
        // before it, which is `pre` of it.
        // Outside a `when` the same holds of a discrete variable, which
        // the language says enters the algorithm holding `pre` of
        // itself: the memories of the digital library write `mem[addr,
        // 1:n]` under a write enable, in no `when` at all.
        let held = |element: &str| {
            inside_when() || record_fields::held_between_events(element, registry, scope)
        };
        if single {
            let indices: Vec<i64> = place
                .iter()
                .map(|p| match p {
                    Expr::Number(n) => Some(*n as i64),
                    other => algorithms::settled_in_body(
                        &substitute_class_constants(
                            other,
                            registry,
                            scope,
                            imports,
                            &bound_names(other, bindings, registry, scope),
                        ),
                        bindings,
                        consts,
                        sizes,
                        registry,
                        scope,
                        imports,
                        depth,
                    )
                    .map(|n| n as i64),
                })
                .collect::<Option<Vec<i64>>>()
                .unwrap_or_default();
            let element = element_name(target, &indices);
            if indices.len() == subscripts.len()
                && !bindings.contains_key(&element)
                // An array an earlier statement bound whole already says
                // what the element holds, and the merge takes it apart
                // into elements: `pre` here would be read through that
                // binding once the whole is split, and come out as `pre`
                // of an expression.
                && (!bindings.contains_key(target)
                    || std::env::var_os("OXIDELICA_NO_MERGE_ELEMENTS").is_some())
                && held(&element)
            {
                branches.push(StatementBranch {
                    condition: None,
                    body: vec![Statement::Assign(
                        target.to_string(),
                        place,
                        Expr::Call("pre".to_string(), vec![Expr::Ref(element)]),
                    )],
                });
            }
        }
        written.push(Statement::If(branches));
    }
    Ok(Some(written))
}

/// Whether a loop left on a condition the compiler cannot decide is
/// written out with a flag. `OXIDELICA_NO_LOOP_EXIT` keeps the old
/// refusal, so that one binary gives both numbers.
fn loop_exit_open() -> bool {
    std::env::var_os("OXIDELICA_NO_LOOP_EXIT").is_none()
}

/// One assignment among the statements: what the right-hand side comes
/// to, put where the left-hand side says - a name, an element of an
/// array, or a member of a record.
///
/// Moved out of `execute` unchanged.
#[expect(clippy::too_many_arguments)]
fn one_assignment(
    target: &str,
    subscripts: &[Expr],
    value: &Expr,
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    fold: bool,
) -> Result<(), String> {
    // What the statement says before anything is put into it, for the
    // statements an assignment may be written out as.
    let as_written = value;
    // `l := h`, where a record inside the local `h` holds nothing yet.
    let hollow = match as_written {
        Expr::Ref(from) => holds_a_hollow_record(from, bindings, registry, scope, imports),
        _ => false,
    };
    // A body may name a constant of a package the way an
    // equation may, and it is resolved where it was
    // written - in this class, not at the call site.
    let value = substitute_class_constants(
        value,
        registry,
        scope,
        imports,
        &bound_names(value, bindings, registry, scope),
    );
    let value = sizes_of_the_empty(&value, bindings, sizes);
    let value = substitute_refs(&value, bindings);
    // Through the array layer, so `c := a .* b` binds a whole
    // array and a scalar stays a scalar.
    //
    // With the caller's records in view: the bindings are substituted
    // in above, so what the array layer reads here is the caller's own
    // spelling - `vs[1]` where the body wrote `v[k]` - and whether
    // that is a record is a thing only the caller's table knows.
    let no_loop_vars = HashMap::new();
    let in_view = records_in_view();
    let shapes = Shapes {
        sizes,
        loop_vars: &no_loop_vars,
        consts,
        records: &in_view,
    };
    // The names the value holds once the bindings are in: each is
    // either one no binding speaks for, or one a binding put there -
    // the caller's own spelling. Neither is this body's to substitute
    // again.
    let mut settled: HashSet<String> = HashSet::new();
    if !resubstitute_all() {
        super::algorithms::walk_expr(&value, &mut |node| {
            if let Expr::Ref(name) = node {
                settled.insert(name.clone());
            }
        });
    }
    // Where each field of the record written to lies in the value, when
    // the value is a record of another class with its fields in another
    // order. Asked before the value comes apart, since a list of fields
    // no longer says whose they are.
    let places = subscripts
        .is_empty()
        .then(|| record_at(target, registry, scope, imports))
        .flatten()
        .and_then(|to| {
            let from = given_record_of(&value, &shapes, registry, scope, imports)?;
            Some(fields_by_name(registry, &to.name, &from))
        })
        .transpose()?
        .flatten();
    let value = expand(&value, &shapes, registry, scope, imports, depth + 1)?.into_expr();
    // Expansion turns `p[i - 1]` into the element's own name,
    // which may itself be bound by an earlier statement - so
    // the bindings are applied once more, to the names expansion
    // made and to no other. Applied to all, a body whose input
    // shares its name with the caller's local substituted twice:
    // `swap` called on `R(c1.re + 10, c1.im)` from a body whose own
    // input is `c1` bound `c1.re` to `c1.re + 10`, found the caller's
    // `c1.re` in its answer, and added the ten again. The complex
    // `cos` of the standard library is written exactly so, and
    // answered `0.199 - 0.310i` for `cos(1 + i)` without a word.
    let value = substitute_refs_but(&value, bindings, &settled);
    // A name bound whole and then written into element by
    // element - `a := zeros(3, 3); a[1, 1] := 5` - has to
    // be taken apart first, or what it was bound to whole
    // would still be what it answers with.
    if !subscripts.is_empty() {
        if let Some(whole) = bindings.remove(target) {
            let mut items = Vec::new();
            fn leaves(expr: &Expr, out: &mut Vec<Expr>) {
                match expr {
                    Expr::Array(items) => items.iter().for_each(|i| leaves(i, out)),
                    one => out.push(one.clone()),
                }
            }
            leaves(&whole, &mut items);
            match sizes.get(target) {
                Some(shape) if index_tuples(shape).len() == items.len() => {
                    for (indices, item) in index_tuples(shape).into_iter().zip(items) {
                        bindings
                            .entry(element_name(target, &indices))
                            .or_insert(item);
                    }
                }
                // Nothing says what shape it is, so it goes
                // back as it was and the write below says
                // what it can.
                _ => {
                    bindings.insert(target.to_string(), whole);
                }
            }
        }
    }
    // An element written at a place only the run knows - `buf[iTick]
    // := u` in the `when` of a model - is one of as many elements as
    // that dimension holds, and which one is a question the run
    // answers. So it is written out as that many guarded writes, `if
    // iTick == j then buf[j] := u`, one per element: each element is
    // then an `if` of its own, and the one the subscript does not name
    // keeps what it held. One guarded write each rather than one
    // `elseif` chain, so the size grows with the length and not with
    // its square.
    if let Some(written) = written_at_run_time(
        target, subscripts, as_written, bindings, consts, sizes, registry, scope, imports, depth,
    )? {
        return execute(
            &written,
            bindings,
            assigned,
            &mut Vec::new(),
            consts,
            sizes,
            registry,
            scope,
            imports,
            depth + 1,
            fold,
        )
        .map(|_| ());
    }
    // `oM[1:mBase, 1:mBase] := ...` names a run of
    // elements rather than one, and what it is given is
    // that many values: the standard library fills a
    // generator's state and a transformation matrix that
    // way. Each element is assigned its own, which is what
    // the run of names comes to.
    //
    // A colon names a run as well - `A[1, :] := ...` is every element
    // of the first row - and its bounds are the length of that
    // dimension, which the declared shape says outright.
    let colon_writes = std::env::var_os("OXIDELICA_NO_COLON_WRITE").is_none();
    if subscripts.iter().any(|s| {
        matches!(s, Expr::Range(_, _, _)) || (colon_writes && matches!(s, Expr::ColonSubscript))
    }) {
        let settled = |e: &Expr| {
            algorithms::settled_in_body(e, bindings, consts, sizes, registry, scope, imports, depth)
        };
        let mut spans: Vec<Vec<i64>> = Vec::new();
        for (dimension, subscript) in subscripts.iter().enumerate() {
            let span = match subscript {
                Expr::ColonSubscript => match sizes.get(target).and_then(|s| s.get(dimension)) {
                    Some(&length) if length >= 0 => (1..=length).collect(),
                    _ => {
                        return Err(format!(
                            "`{target}` is given a whole dimension {} whose length \
                             this compiler cannot see",
                            dimension + 1
                        ))
                    }
                },
                Expr::Range(from, step, to) => {
                    let (Some(from), Some(to)) = (settled(from), settled(to)) else {
                        return Err(format!(
                            "`{target}` is given a run of elements whose bounds \
                             this compiler cannot see"
                        ));
                    };
                    let step = step.as_ref().and_then(|s| settled(s)).unwrap_or(1.0);
                    std::iter::successors(Some(from), |at| {
                        Some(at + step).filter(|next| (next - to) * step <= 0.0)
                    })
                    .map(|at| at as i64)
                    .collect()
                }
                one => match settled(one) {
                    Some(at) => vec![at as i64],
                    None => {
                        return Err(format!(
                            "the subscript of `{target}` must be a whole number \
                             the compiler can see"
                        ))
                    }
                },
            };
            spans.push(span);
        }
        // Every element the run covers, in the order the
        // language writes an array out: the last subscript
        // moves fastest.
        let mut named: Vec<Vec<i64>> = vec![Vec::new()];
        for span in &spans {
            named = named
                .iter()
                .flat_map(|so_far| {
                    span.iter().map(move |at| {
                        let mut with = so_far.clone();
                        with.push(*at);
                        with
                    })
                })
                .collect();
        }
        // What it is given, written out the same way.
        fn leaves(expr: &Expr, out: &mut Vec<Expr>) {
            match expr {
                Expr::Array(items) => items.iter().for_each(|i| leaves(i, out)),
                one => out.push(one.clone()),
            }
        }
        let mut items = Vec::new();
        leaves(&value, &mut items);
        // A run of elements may be given one call that answers with
        // as many: a random generator's first state is `state :=
        // initialState(seed, global)`, and what stands here is the
        // call rather than the list it comes to. Each element takes
        // its own place of the answer, which is how a body written
        // outside Modelica hands over several numbers at once.
        if items.len() == 1 && named.len() > 1 {
            // The call answers with several numbers and what stands
            // here is one place of it: the array output of a random
            // generator arrives as `call(...)[k]`, where `k` is where
            // its first element sits among the answers. The elements
            // after it are the places after that.
            let spread = match &items[0] {
                Expr::Index(call, subscripts) => match (call.as_ref(), subscripts.as_slice()) {
                    (Expr::Call(called, _), [Expr::Number(first)])
                        if crate::outside::written_here(called) =>
                    {
                        Some((call.as_ref().clone(), *first as usize))
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some((call, first)) = spread {
                items = (0..named.len())
                    .map(|step| {
                        Expr::Index(
                            std::sync::Arc::new(call.clone()),
                            vec![Expr::Number((first + step) as f64)],
                        )
                    })
                    .collect();
            }
        }
        if items.len() != named.len() {
            return Err(format!(
                "`{target}` is given a run of {} element(s) and {} value(s)",
                named.len(),
                items.len()
            ));
        }
        for (indices, item) in named.into_iter().zip(items) {
            let one = element_name(target, &indices);
            if !assigned.contains(&one) {
                assigned.push(one.clone());
            }
            bindings.insert(one, item);
        }
        return Ok(());
    }
    // `c[i] := ...` lands on the element's own name.
    let target = if subscripts.is_empty() {
        target.to_string()
    } else {
        let indices = subscripts
            .iter()
            .map(|subscript| {
                // The place written to may be named by a constant of
                // the package, as the value may: the moist air writes
                // `dddX[Water] := ...` with `Water = 1` a constant of
                // `MoistAir`. The value was resolved where the body
                // was written and the place was not, so `Water` was
                // asked of the bindings, which never heard of it.
                let subscript = match std::env::var_os("OXIDELICA_NO_PLACE_CONSTANTS") {
                    None => substitute_class_constants(
                        subscript,
                        registry,
                        scope,
                        imports,
                        &bound_names(subscript, bindings, registry, scope),
                    ),
                    Some(_) => subscript.clone(),
                };
                let subscript = substitute_refs(&subscript, bindings);
                // A subscript may be written with a
                // length rather than a digit, and only the
                // array layer knows a length.
                algorithms::settled_in_body(
                    &subscript, bindings, consts, sizes, registry, scope, imports, depth,
                )
                .filter(|v| v.fract() == 0.0 && *v >= 1.0)
                .map(|v| v as i64)
                .ok_or_else(|| {
                    format!(
                        "the subscript of `{target}` must be a whole number the compiler can see"
                    )
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        element_name(target, &indices)
    };
    // A record assigned whole - `qm := mosCalcDEVqmeyer(...)` - is
    // given the fields the function gathered, one list in the order
    // the record declares them. Kept under its own name it answers
    // nothing when a later statement asks for `qm.qm_capgd`, and the
    // model was refused for an unknown variable. So it is taken apart
    // here, into the field names the rest of the body reads.
    let base_name = target.split('[').next().unwrap_or(&target).to_string();
    // The same for one element of an array of records: `o[1] :=
    // Complex(...)` of the ice's Gibbs function, read afterwards as
    // `o[1].re`. `OXIDELICA_NO_RECORD_ELEMENT_WRITES` leaves it whole.
    let element_probe =
        !subscripts.is_empty() && std::env::var_os("OXIDELICA_NO_RECORD_ELEMENT_WRITES").is_none();
    if subscripts.is_empty() || element_probe {
        let fields = match element_probe {
            true => record_fields_named_any(&base_name, registry, scope, imports),
            false => record_fields_named(&target, registry, scope, imports),
        };
        if let Some(fields) = fields {
            if let Expr::Array(items) = &value {
                if items.len() == fields.len() {
                    bindings.remove(&target);
                    for (at, field) in fields.into_iter().enumerate() {
                        let item = &items[places.as_ref().map_or(at, |places| places[at])];
                        let member = format!("{target}.{field}");
                        if hollow {
                            if !assigned.contains(&member) {
                                assigned.push(member.clone());
                            }
                            bindings.insert(member, item.clone());
                            continue;
                        }
                        bind_member(member, item, bindings, assigned, registry, scope, imports);
                    }
                    return Ok(());
                }
            }
            // The other way a whole record arrives: under the name of
            // another record, which was itself bound field by field
            // and so has no value of its own to substitute. `out_c :=
            // in_c` is how the Spice3 precalculations start - copy
            // what was handed in, then write over the handful of
            // fields this step works out - and a name that answers
            // nothing left every field not written over with no value
            // at all. Copied field by field it is the same statement
            // the writer meant, and the fields the step assigns after
            // it overwrite their copies in the ordinary way.
            if let Expr::Ref(from) = &value {
                let copied: Vec<(String, Expr)> = fields
                    .iter()
                    .filter_map(|field| {
                        let held = bindings.get(&format!("{from}.{field}"))?;
                        Some((format!("{target}.{field}"), held.clone()))
                    })
                    .collect();
                if !copied.is_empty() {
                    bindings.remove(&target);
                    for (member, held) in copied {
                        if !assigned.contains(&member) {
                            assigned.push(member.clone());
                        }
                        bindings.insert(member, held);
                    }
                    return Ok(());
                }
            }
        }
    }
    if !assigned.contains(&target) {
        assigned.push(target.to_string());
    }
    // Inside a `while`, a value that folds to a number is stored as
    // one, or the expressions would double in size with every round.
    // A value worked out of a string folds to a number as well, and a
    // loop that counts back from the length of a piece of text cannot
    // start without it: `i := length(s) - length(needle) + 1` is the
    // first line of every search the standard library writes.
    let value = match settled_truth(&value, consts, &texts_in_view()) {
        Some(number) if fold || holds_a_string(&value) => settled_as(&value, number),
        _ => value,
    };
    bindings.insert(target, value);
    Ok(())
}

/// What a value that settled comes to, written in its own kind.
///
/// A flag worked out inside a loop is still a flag: `result := false`
/// under an `if` of a search comes out of the merge as a choice
/// between two truths, and written as the number 0 it reached the
/// model as `ideal = 0`, a Boolean against an Integer, which the type
/// layer rightly refused. The number is the same; what changes is that
/// the kind the author wrote survives the folding.
/// `OXIDELICA_NO_BOOL_FOLD` folds every kind to a number, as before,
/// so that one binary can be measured both ways.
pub(super) fn settled_as(value: &Expr, number: f64) -> Expr {
    if std::env::var_os("OXIDELICA_NO_BOOL_FOLD").is_none() && reads_as_boolean(value) {
        Expr::Bool(number != 0.0)
    } else {
        Expr::Number(number)
    }
}

/// Whether a value is a truth by its form: a Boolean literal or
/// operator, or a choice every arm of which is one.
fn reads_as_boolean(value: &Expr) -> bool {
    match value {
        Expr::If(_, taken, otherwise) => reads_as_boolean(taken) && reads_as_boolean(otherwise),
        _ => is_boolean(value),
    }
}

/// Whether an expression asks something of a string.
///
/// A value that only does arithmetic is left as it was written, so
/// that what the model says stays legible; one that measures or
/// compares a piece of text is worth folding wherever it stands,
/// because the layers after this one have no strings to fold it
/// with.
fn holds_a_string(expr: &Expr) -> bool {
    let mut found = false;
    super::clocks::walk_calls(expr, &mut |name| {
        if name.starts_with("ModelicaStrings_") {
            found = true;
        }
    });
    found
}

/// The trail of names asked for while a refusal was being made, as a
/// suffix for it.
///
/// A media function is declared in a base and called with the state
/// of the medium at hand, and which of the two a name landed on is
/// the whole of the question. The trail says it: what was asked, from
/// where, and what it came to. Only the last few, and only the ones
/// that landed somewhere other than where they were asked - the rest
/// is the ordinary business of finding a class and says nothing.
pub(super) fn where_the_names_landed() -> String {
    let trail = super::lookup::Trail::so_far();
    let told: Vec<String> = trail
        .iter()
        .rev()
        .filter(|(asked, from, landed)| match landed {
            None => false,
            Some(landed) => landed != asked && !from.is_empty(),
        })
        .take(4)
        .map(|(asked, from, landed)| {
            let landed = landed.as_deref().unwrap_or("nothing");
            format!("`{asked}` asked from `{from}` landed on `{landed}`")
        })
        .collect();
    match told.is_empty() {
        true => String::new(),
        false => format!("; the names it asked for: {}", told.join(", ")),
    }
}

/// The fields a name's declaration holds, where that declaration is a
/// record of the class being worked out. `None` for anything else: a
/// number, an array, a name from somewhere other than this body.
fn record_fields_named_any(
    name: &str,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<Vec<String>> {
    let class = registry.get(scope)?;
    let declared = class.components.iter().find(|c| c.name == name)?;
    // Only a local: an output array of records is read back whole by
    // whoever called, so its elements stay whole
    // (`symmetricTransformationMatrix` writes `tM[i, j] := fromPolar(...)`).
    if declared.causality != Causality::None {
        return None;
    }
    let held = lookup(registry, &declared.type_name, scope, imports)?;
    if held.kind != ClassKind::Record {
        return None;
    }
    let fields = record_fields_of(registry, held, 0);
    (!fields.is_empty()).then_some(fields)
}

fn record_fields_named(
    name: &str,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<Vec<String>> {
    let fields = record_fields_of(registry, record_at(name, registry, scope, imports)?, 0);
    match fields.is_empty() {
        true => None,
        false => Some(fields),
    }
}

/// The record a name of this class stands for, where the name may be the
/// path of a record inside another: `h.k` of a local `h`.
pub(super) fn record_at<'a>(
    name: &str,
    registry: &HashMap<&'a str, &'a ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<&'a ClassDef> {
    let Some((root, below)) = name.split_once('.') else {
        return record_named(name, registry, scope, imports);
    };
    if super::record_fields::nested_records_whole() || name.contains('[') {
        return None;
    }
    let of = record_named(root, registry, scope, imports)?;
    super::record_fields::nested(registry, of)
        .iter()
        .find(|(path, _)| path == below)
        .and_then(|(_, held)| registry.get(held.as_str()).copied())
}

/// Whether the record `name` of this body has a record inside it with a
/// field nothing has given a value. Copied field by field, that field
/// would be read under its bare path, which is the caller's to answer.
fn holds_a_hollow_record(
    name: &str,
    bindings: &HashMap<String, Expr>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> bool {
    let Some(of) = record_at(name, registry, scope, imports) else {
        return false;
    };
    if bindings.contains_key(name) {
        return false;
    }
    let nested = super::record_fields::nested(registry, of);
    nested.iter().any(|(path, held)| {
        let under = format!("{name}.{path}");
        let Some(held) = registry.get(held.as_str()) else {
            return false;
        };
        !bindings.contains_key(&under)
            && super::record_fields::record_components(registry, held, 0)
                .iter()
                .filter(|field| {
                    let inside = format!("{path}.{}", field.name);
                    field.dimensions.is_empty() && !nested.iter().any(|(path, _)| *path == inside)
                })
                .any(|field| !bindings.contains_key(&format!("{under}.{}", field.name)))
    })
}

/// Bind one field of a record given whole. A field that is a record itself
/// is bound by its own fields, which is how the body reads it.
fn bind_member(
    member: String,
    item: &Expr,
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) {
    if let Expr::Array(items) = item {
        if let Some(fields) = record_at(&member, registry, scope, imports)
            .map(|of| record_fields_of(registry, of, 0))
            .filter(|fields| !fields.is_empty() && fields.len() == items.len())
        {
            bindings.remove(&member);
            for (field, item) in fields.into_iter().zip(items) {
                let below = format!("{member}.{field}");
                bind_member(below, item, bindings, assigned, registry, scope, imports);
            }
            return;
        }
    }
    if !assigned.contains(&member) {
        assigned.push(member.clone());
    }
    bindings.insert(member, item.clone());
}

/// The record class one name of this class is declared with.
fn record_named<'a>(
    name: &str,
    registry: &HashMap<&'a str, &'a ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<&'a ClassDef> {
    let class = registry.get(scope)?;
    let declared = class.components.iter().find(|c| c.name == name)?;
    if !declared.dimensions.is_empty() {
        return None;
    }
    lookup(registry, &declared.type_name, scope, imports)
        .filter(|held| held.kind == ClassKind::Record)
}

/// What an expression comes to, where a string may stand in it.
///
/// `const_eval` works out arithmetic and knows nothing of strings, so
/// a condition that compares two of them has no truth to it as far as
/// that layer can see: `substring(s, i, i) == "c"` is a comparison it
/// cannot make. Folding the strings first turns such a comparison
/// into the Boolean it stands for, and then the arithmetic layer can
/// finish.
///
/// It is the same two steps a component's condition is settled by,
/// and `findLast` needs them: its `while` goes round until the piece
/// of text it is looking at is the one it was looking for.
/// What a condition governing a body's control flow comes to.
///
/// A `while` head and a branch condition were decided by arithmetic
/// and strings alone, while every assignment in the same body was
/// decided by `settled_in_body`, which may also ask the array layer.
/// That difference is the whole of the `LossyGear` family's refusal:
/// `cmp(v[1])` hands a subscript of a parameter vector in, the body
/// writes its own counter from inside a branch, and the branch
/// condition reads the argument - so the trip count was declared
/// unsettled for a value that folds perfectly well one layer down.
/// `v[1]` is a number the array layer can produce; a condition is
/// asked the same question the assignments beside it are asked.
///
/// The cheap half is asked first and the array layer only where it
/// could not answer, which is the order `settled_in_body` itself
/// keeps.
///
/// `OXIDELICA_NO_BODY_CONDITIONS=1` stops at the cheap half, so that
/// one binary gives both numbers.
#[expect(clippy::too_many_arguments)]
pub(super) fn settled_condition(
    expr: &Expr,
    bindings: &HashMap<String, Expr>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Option<f64> {
    if let Some(number) = settled_truth(expr, consts, &texts_in_view()) {
        return Some(number);
    }
    if std::env::var_os("OXIDELICA_NO_BODY_CONDITIONS").is_some() {
        return None;
    }
    // The old order, kept behind its switch so that one binary can be
    // measured both ways: the package's constants asked of the
    // condition after the bindings were put in. See
    // [`condition_as_written`] for why that order was dear.
    let expr = match condition_constants_after() {
        true => substitute_class_constants(expr, registry, scope, imports, &[]),
        false => expr.clone(),
    };
    if let Some(number) = settled_truth(&expr, consts, &texts_in_view()) {
        return Some(number);
    }
    algorithms::settled_in_body(
        &expr, bindings, consts, sizes, registry, scope, imports, depth,
    )
}

/// A condition of a body's control flow with the constants of the
/// package it was written in put in, before the bindings are.
///
/// The reference moist air asks `if (useDissociation == false)` with
/// `useDissociation` a `constant Boolean` of `ReferenceMoistAir`.
/// Undecided, both branches were merged, and a local written only in
/// the `else` - `Mmix` - had no value for the branch that does not
/// write it.
///
/// The constants are asked of the condition as the body wrote it, the
/// order an assignment's value keeps. Asked after the bindings were
/// put in, as first written, the question went to every name the
/// caller had handed over - whole flat paths of the model, each of
/// them a lookup through the registry for a constant that is not one -
/// and the series that brought it in looked up 72 million more names
/// over the library, 48 million of them in fluid models it gained
/// nothing in. `OXIDELICA_CONDITION_CONSTANTS_AFTER=1` restores that
/// order and `OXIDELICA_NO_CONDITION_CONSTANTS=1` asks neither.
pub(super) fn condition_as_written(
    condition: &Expr,
    bindings: &HashMap<String, Expr>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Expr {
    match std::env::var_os("OXIDELICA_NO_CONDITION_CONSTANTS").is_none()
        && !condition_constants_after()
    {
        true => substitute_class_constants(
            condition,
            registry,
            scope,
            imports,
            &bound_names(condition, bindings, registry, scope),
        ),
        false => condition.clone(),
    }
}

/// Whether a call standing as a statement has the constants of its
/// scope put into its arguments. `OXIDELICA_NO_CALL_CONSTANTS=1` hands
/// them on as written, so that one binary gives both numbers.
fn call_constants_open() -> bool {
    std::env::var_os("OXIDELICA_NO_CALL_CONSTANTS").is_none()
}

/// Whether the old, dear order is asked for; see [`condition_as_written`].
fn condition_constants_after() -> bool {
    std::env::var_os("OXIDELICA_NO_CONDITION_CONSTANTS").is_none()
        && std::env::var_os("OXIDELICA_CONDITION_CONSTANTS_AFTER").is_some()
}

pub(super) fn settled_truth(
    expr: &Expr,
    consts: &HashMap<String, f64>,
    texts: &HashMap<String, String>,
) -> Option<f64> {
    if let Some(number) = const_eval(expr, consts) {
        return Some(number);
    }
    let folded = strings::fold(expr, texts, consts).ok()?;
    const_eval(&folded, consts)
}

/// The strings in view, for a fold that may need them.
///
/// Nothing puts any here yet: what a body works out of a string it
/// works out of one written in the body itself - `substring(s, i, i)`
/// where `s` came in as an argument - and those arrive as literals.
/// A class's own `String` parameters do not reach this far, which is
/// why a file name held in one still stands.
pub(super) fn texts_in_view() -> HashMap<String, String> {
    TEXTS.with(|held| held.borrow().clone())
}

thread_local! {
    /// The `String` parameters the class being instantiated settled.
    ///
    /// A body folds a comparison of two strings only if it knows what
    /// they say, and what they say is worked out by the class the
    /// call was written in - long before this pass runs. The class
    /// leaves them here on its way in, because the road from there to
    /// a loop head runs through a dozen signatures that have no
    /// business carrying a dictionary of text.
    static TEXTS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

thread_local! {
    /// The record instances the class being instantiated has in view.
    ///
    /// A body is worked out with an empty table of records, and that
    /// is right for the body's own names: what the caller declared
    /// means nothing inside a function. It is wrong for what the
    /// caller handed over. `activePower` takes `Complex v[:]` and
    /// hands each element to `real`, a function written for one
    /// record; with no table to ask, `v[k]` - which by then is the
    /// caller's own `vs[1]` - read as a plain number, the call was
    /// inlined whole rather than spread over the elements, and the
    /// body came back naming a record where a number belonged. The
    /// model then refused a storey lower for an unknown variable,
    /// which is a value gone missing rather than a refusal owed.
    ///
    /// So the caller's table travels with the fold, the way the
    /// caller's strings already do: the road from the class to a body
    /// runs through a dozen signatures with no business carrying one.
    /// Only names the caller declared are in it, so a body's own `v`
    /// is not found here and is read exactly as before.
    static RECORDS: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
}

/// The records in view, for a body that may be handed one.
///
/// `OXIDELICA_NO_CALLER_RECORDS=1` empties the table, so that one
/// binary can be measured with the caller's records in view and
/// without them.
pub(super) fn records_in_view() -> HashMap<String, String> {
    if std::env::var_os("OXIDELICA_NO_CALLER_RECORDS").is_some() {
        return HashMap::new();
    }
    RECORDS.with(|held| held.borrow().clone())
}

/// Let the records a class has in view be seen while its bodies are
/// worked out, and put back whatever was in view before.
pub(super) struct Records(HashMap<String, String>);

impl Records {
    pub(super) fn in_view(records: &HashMap<String, String>) -> Records {
        Records(RECORDS.with(|held| held.replace(records.clone())))
    }
}

impl Drop for Records {
    fn drop(&mut self) {
        RECORDS.with(|held| *held.borrow_mut() = std::mem::take(&mut self.0));
    }
}

/// Let the strings a class settled be seen while its bodies are
/// worked out, and put back whatever was in view before.
pub(super) struct Texts(HashMap<String, String>);

impl Texts {
    pub(super) fn in_view(texts: &HashMap<String, String>) -> Texts {
        Texts(TEXTS.with(|held| held.replace(texts.clone())))
    }
}

impl Drop for Texts {
    fn drop(&mut self) {
        TEXTS.with(|held| *held.borrow_mut() = std::mem::take(&mut self.0));
    }
}

thread_local! {
    /// What runs after the `if` being worked out, for the `if`s
    /// nested inside it.
    ///
    /// A branch is executed on its own, and what its variables are
    /// read by afterwards decides which of them need a merged value.
    /// The statements after an inner `if` are only the rest of the
    /// branch it sits in - `Q := Q*0.5/sqrt(t)` of a quaternion
    /// conversion is after the outer one - so the outer `if` leaves
    /// its own rest here for the inner ones to look at.
    static AFTERWARDS: RefCell<Vec<Vec<Statement>>> = const { RefCell::new(Vec::new()) };
}

/// Let what follows an `if` be seen while its branches are worked
/// out, and take it away again after.
struct Afterwards;

impl Afterwards {
    fn holding(rest: &[Statement]) -> Afterwards {
        AFTERWARDS.with(|held| held.borrow_mut().push(rest.to_vec()));
        Afterwards
    }
}

impl Drop for Afterwards {
    fn drop(&mut self) {
        AFTERWARDS.with(|held| {
            held.borrow_mut().pop();
        });
    }
}

thread_local! {
    /// Whether the statements being worked out are the body of a
    /// `when` of a model.
    ///
    /// What a branch leaves alone means two different things on the
    /// two sides of that line: in a function body it is the local's
    /// start, and at an event it is the value the variable already
    /// held. The road from the lift in `equations.rs` down to the
    /// merge runs through half a dozen signatures that have no
    /// business carrying a flag, so the lift leaves it here.
    static IN_WHEN: RefCell<usize> = const { RefCell::new(0) };
}

/// Mark the statements being worked out as the body of a `when`, and
/// unmark them again after.
pub(super) struct InWhen;

impl InWhen {
    pub(super) fn body() -> InWhen {
        IN_WHEN.with(|depth| *depth.borrow_mut() += 1);
        InWhen
    }
}

impl Drop for InWhen {
    fn drop(&mut self) {
        IN_WHEN.with(|depth| *depth.borrow_mut() -= 1);
    }
}

/// Whether what is being executed is the body of a `when` of a model.
fn inside_when() -> bool {
    IN_WHEN.with(|depth| *depth.borrow() > 0)
}

/// Put the `when` bracket aside while a function body is worked out,
/// and hand it back after.
///
/// A function called from inside a `when` is still a function: its
/// locals are the language's, started at what their type starts at,
/// and nothing there has a `pre` to keep. Without this the bracket
/// would follow the call in and answer about the caller's event.
pub(super) struct OutsideWhen(usize);

impl OutsideWhen {
    pub(super) fn body() -> OutsideWhen {
        OutsideWhen(IN_WHEN.with(|depth| std::mem::take(&mut *depth.borrow_mut())))
    }
}

impl Drop for OutsideWhen {
    fn drop(&mut self) {
        IN_WHEN.with(|depth| *depth.borrow_mut() = self.0);
    }
}

/// Whether a name is read after the statements given, counting what
/// runs after every `if` these sit inside.
///
/// And counting whoever called: an output of the function being
/// worked out is read when the body ends, by the caller, whatever the
/// statements say. `seedOut[1] := 1` under `if seedOut[1] == 0` of the
/// Clocked random generator is read by no statement after it, and was
/// left in its branch, so the element came out as the name of a local
/// nobody had or, where an earlier assignment stood, as that earlier
/// value with the branch forgotten.
fn read_after(rest: &[Statement], name: &str) -> bool {
    if read_later(rest, name, 0) {
        return true;
    }
    if std::env::var_os("OXIDELICA_NO_OUTPUTS_READ_AFTER").is_none()
        && OUTPUTS.with(|held| {
            held.borrow()
                .last()
                .is_some_and(|outputs| outputs.iter().any(|output| output == name))
        })
    {
        return true;
    }
    // In the algorithm of a model, outside any function, what is
    // written is the section's answer and the model reads it after,
    // whatever the statements say. `buf[iTick] := u` written out as
    // one guarded write per element had the last of them followed by
    // nothing, and that element was left in its branch with no
    // equation at all; and an array a model's `if` writes and nothing
    // after reads was refused as having no value.
    if !in_function_body() && std::env::var_os("OXIDELICA_NO_RUN_TIME_PLACE").is_none() {
        return true;
    }
    AFTERWARDS.with(|held| held.borrow().iter().any(|outer| read_later(outer, name, 0)))
}

thread_local! {
    /// The outputs of each function body being worked out, innermost
    /// last.
    static OUTPUTS: RefCell<Vec<Vec<String>>> = const { RefCell::new(Vec::new()) };
}

/// Name the outputs of the body about to be worked out, and forget
/// them again after.
pub(super) struct BodyOutputs;

impl BodyOutputs {
    pub(super) fn naming(outputs: Vec<String>) -> BodyOutputs {
        OUTPUTS.with(|held| held.borrow_mut().push(outputs));
        BodyOutputs
    }
}

impl Drop for BodyOutputs {
    fn drop(&mut self) {
        OUTPUTS.with(|held| {
            held.borrow_mut().pop();
        });
    }
}

/// One `if` among the statements: the branch whose condition holds is
/// executed, and where the condition cannot be settled the branches
/// are executed apart and what they assign is merged into one value
/// per variable.
///
/// `Some(flow)` where the branch left the body early, `None` where
/// execution goes on with the statement after.
///
/// Moved out of `execute` unchanged.
#[expect(clippy::too_many_arguments)]
fn one_if_statement(
    branches: &[StatementBranch],
    rest: &[Statement],
    bindings: &mut HashMap<String, Expr>,
    assigned: &mut Vec<String>,
    asserts: &mut Vec<(Expr, String)>,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
    fold: bool,
) -> Result<Option<Flow>, String> {
    // A condition the compiler can decide picks one branch,
    // and only that one runs. Merging both would be the
    // same answer written at greater length - and where a
    // body calls itself, it would be no answer at all: the
    // branch that ends the recursion cannot end it if the
    // branch that continues it is taken as well.
    let decidable = branches.iter().all(|branch| {
        branch.condition.as_ref().is_none_or(|condition| {
            settled_condition(
                &substitute_refs(
                    &condition_as_written(condition, bindings, registry, scope, imports),
                    bindings,
                ),
                bindings,
                consts,
                sizes,
                registry,
                scope,
                imports,
                depth,
            )
            .is_some()
        })
    });
    // A branch that may `break` or `return` cannot be
    // merged symbolically either - whether it fires must be
    // known. The conditions are decided and only the taken
    // branch runs, its flow passed on.
    if decidable || branches.iter().any(|b| has_flow_control(&b.body)) {
        let mut taken = None;
        for branch in branches {
            match &branch.condition {
                None => {
                    taken = Some(&branch.body);
                    break;
                }
                Some(condition) => {
                    let condition =
                        condition_as_written(condition, bindings, registry, scope, imports);
                    let condition = substitute_refs(&condition, bindings);
                    let value = settled_condition(
                        &condition, bindings, consts, sizes, registry, scope, imports, depth,
                    )
                    .ok_or_else(|| {
                        format!(
                            "a branch holding `break` or `return` \
                             {UNDECIDABLE_LEAVING}"
                        )
                    })?;
                    if value != 0.0 {
                        taken = Some(&branch.body);
                        break;
                    }
                }
            }
        }
        if let Some(body) = taken {
            let flow = execute(
                body,
                bindings,
                assigned,
                asserts,
                consts,
                sizes,
                registry,
                scope,
                imports,
                depth + 1,
                fold,
            )?;
            if flow != Flow::Normal {
                return Ok(Some(flow));
            }
        }
        return Ok(None);
    }
    let before = bindings.clone();
    // Each branch finds the files as the `if` found them, and what they
    // are after it is known only where no branch changed any.
    let files = files::mark();
    let mut files_changed = false;
    // What follows this `if` is what the `if`s inside its branches
    // are read by: their own rest ends where the branch does.
    let _afterwards = Afterwards::holding(rest);
    let mut outcomes: Vec<(Option<Expr>, HashMap<String, Expr>)> = Vec::new();
    for branch in branches {
        let mut local = before.clone();
        // What a branch checks holds only while that branch is the one
        // taken. `Modelica.Utilities.Streams.error(text)` is
        // `assert(false, text)` in the standard library, so a branch
        // that shouts on a condition the compiler cannot decide hands
        // out a check that is false outright: carried out of the `if`
        // bare, it fires at the first step of every run whatever the
        // condition says. The boundary check of the Fluid library is
        // written that way, and twelve models refused at t = 0 for a
        // branch none of them takes.
        let mark = asserts.len();
        let aside = algorithms::checks_mark();
        execute(
            &branch.body,
            &mut local,
            assigned,
            asserts,
            consts,
            sizes,
            registry,
            scope,
            imports,
            depth + 1,
            fold,
        )?;
        let files_before_condition = files::number();
        let condition = branch
            .condition
            .as_ref()
            .map(|c| {
                let c = substitute_class_constants(
                    c,
                    registry,
                    scope,
                    imports,
                    &bound_names(c, &before, registry, scope),
                );
                let c = substitute_refs(&c, &before);
                // The names the condition holds once the bindings are
                // in are not this body's to substitute again - the
                // same rule `one_assignment` keeps for a value. Applied
                // to all of them, `n := n + 1; if n == 2` read
                // `(n + 1) + 1 == 2`, and `pre(n) + 1` became
                // `pre(pre(n) + 1)`.
                let mut settled: HashSet<String> = HashSet::new();
                if !resubstitute_condition() {
                    super::algorithms::walk_expr(&c, &mut |node| {
                        if let Expr::Ref(name) = node {
                            settled.insert(name.clone());
                        }
                    });
                }
                // The condition has to come to one truth,
                // but may be written over arrays to get
                // there: `if Q*Q_guess >= 0` asks which of
                // two four-vectors points the same way.
                let no_loop_vars = HashMap::new();
                let shapes = Shapes {
                    sizes,
                    loop_vars: &no_loop_vars,
                    consts,
                    records: no_records(),
                };
                expand(&c, &shapes, registry, scope, imports, depth + 1)?
                    .scalar()
                    .map(|c| {
                        // `b[1] > 0` is a subscript before it is
                        // expanded and the name `b[1]` after, and an
                        // element is bound under that name. Substituted
                        // only before, the element a branch reads was
                        // left as a name nothing in the flat model has.
                        if std::env::var_os("OXIDELICA_NO_OUTPUTS_READ_AFTER").is_some() {
                            c
                        } else {
                            substitute_refs_but(&c, &before, &settled)
                        }
                    })
            })
            .transpose()?;
        // The branch above was worked out before its condition was, so a
        // condition that itself changes a file was read a step late.
        if files::number() != files_before_condition {
            return Err(
                "the condition of an `if` changes a file as it is asked, which is not followed \
                 here"
                    .to_string(),
            );
        }
        // A branch is taken where its own condition holds and none
        // before it did, and that conjunction is what guards its
        // checks. The `else` has no condition of its own, but it still
        // has the ones before it: left bare, `assert(false, ...)` in an
        // `else` fired at the first step of a run whose inputs chose
        // the branch above it. Its own condition alone is not enough
        // for an `elseif` either, which would shout wherever an earlier
        // branch was the one taken.
        let old_guard = std::env::var_os("OXIDELICA_OLD_BRANCH_GUARD").is_some();
        let taken = if old_guard {
            condition.clone()
        } else {
            let not_before = outcomes
                .iter()
                .filter_map(|(earlier, _)| earlier.clone())
                .map(|earlier| Expr::Not(std::sync::Arc::new(earlier)))
                .reduce(|a, b| Expr::And(std::sync::Arc::new(a), std::sync::Arc::new(b)));
            match (not_before, condition.clone()) {
                (Some(before), Some(own)) => Some(Expr::And(
                    std::sync::Arc::new(before),
                    std::sync::Arc::new(own),
                )),
                (before, own) => own.or(before),
            }
        };
        if let Some(taken) = &taken {
            let otherwise = Expr::Not(std::sync::Arc::new(taken.clone()));
            for (check, _) in asserts.iter_mut().skip(mark) {
                *check = Expr::Or(
                    std::sync::Arc::new(otherwise.clone()),
                    std::sync::Arc::new(check.clone()),
                );
            }
            algorithms::checks_guarded(aside, taken, true);
        }
        outcomes.push((condition, local));
        files_changed |= files::number() != files.number();
        files::put_back(files.clone());
    }
    if files_changed {
        files::lose("they were changed under a condition only the run knows");
    }
    // One array, one spelling. A branch that writes `ns := fill(7, 2)`
    // binds the bare name, and one that writes `ns[i]` in a loop binds
    // the elements: merged as they stand, those are two names, each
    // given its own fallback, and the flat model gets two answers for
    // every element. Where any side spells an array by its elements,
    // every side's whole binding is taken apart the way
    // `one_assignment` takes one apart before an element is written.
    let mut before = before;
    if std::env::var_os("OXIDELICA_NO_MERGE_ELEMENTS").is_none() {
        for name in split_whole_arrays(&mut before, &mut outcomes, sizes) {
            // The elements no branch touched keep what the whole held,
            // under their own names, since the whole name is gone.
            if bindings.remove(&name).is_some() {
                for indices in index_tuples(&sizes[&name]) {
                    let one = element_name(&name, &indices);
                    if let Some(value) = before.get(&one) {
                        bindings.insert(one, value.clone());
                    }
                }
            }
            // What the algorithm assigns is now the elements, not the
            // name that no binding answers for any more.
            if let Some(at) = assigned.iter().position(|a| *a == name) {
                assigned.remove(at);
                for indices in index_tuples(&sizes[&name]) {
                    let one = element_name(&name, &indices);
                    if !assigned.contains(&one) {
                        assigned.push(one);
                    }
                }
            }
        }
    }
    // Every variable any branch wrote gets one merged value.
    let mut touched: Vec<String> = Vec::new();
    for (_, local) in &outcomes {
        for name in local.keys() {
            if before.get(name) != local.get(name) && !touched.contains(name) {
                touched.push(name.clone());
            }
        }
    }
    touched.sort();
    for name in touched {
        // A working array filled and used inside one branch
        // and never looked at again needs no merged value:
        // `o` of the steam tables holds the powers of a
        // pressure while the branch builds a temperature
        // from them, and asking what it should be where
        // another branch never set it has no answer and no
        // question. Fifty-three models stood at that
        // refusal. What is read after the `if` is merged as
        // before; the rest is left in the branch it belongs
        // to, which is also the cheaper answer, since a
        // merged array is a nest of conditions expanded
        // again at every use.
        //
        // Only an array is left behind this way. A scalar
        // costs nothing to merge, and one of them is the
        // function's own output, which is read by whoever
        // called rather than by any statement here - so
        // asking these statements alone would drop it.
        // The merged names are the elements - `o[3]` -
        // while the declaration is of the whole, so the
        // subscripts come off before asking.
        let whole = name.split('[').next().unwrap_or(&name);
        let an_array = sizes.contains_key(whole);
        if an_array && !read_after(rest, &name) && !read_after(rest, whole) {
            continue;
        }
        // A variable of a function body that no branch
        // wrote still has a value: the language says an
        // unassigned local starts at what its type starts
        // at, and a `Real` starts at zero. The steam
        // tables are written that way on purpose - the
        // boiling curve fills `cp` on one side of the
        // region 3 boundary and `cv` on the other, and
        // each is meant to be left at zero where the other
        // was set. Refusing that took thirty-two models
        // out, the whole of the Fluid examples among them.
        // Outside a function the same shape is a real
        // mistake and is still refused: a model's
        // algorithm has to say what the variable is before
        // the `if` decides whether to change it.
        // An `if` whose branches write arrays is left
        // alone: a quaternion conversion assigns four
        // elements in each of four branches, and giving
        // its scalars a start lets the whole thing be
        // inlined - four elements of nested conditions,
        // expanded again at every use. One multi-body
        // model went from a second and a half to half a
        // minute that way, and the library from seventeen
        // seconds to a quarter of an hour. What the
        // library needs this rule for is bodies that
        // decide a scalar or a record field one way or
        // another, and those cost nothing.
        // What a branch wrote, not what the frame holds. A branch is
        // worked out on a copy of everything standing before the
        // `if`, so its bindings name the whole body - arguments and
        // all - and asking that copy whether an array is in it
        // answers about the signature rather than about the branch. A
        // Spice3 transistor takes a vector of four voltages as its
        // eighth argument and writes no array anywhere; read the old
        // way, every `if` in it counted as one that writes arrays.
        let writes_arrays = outcomes.iter().any(|(_, local)| {
            local.iter().any(|(written, value)| {
                sizes.contains_key(written) && before.get(written) != Some(value)
            })
        });
        // A local nothing has assigned is no value to fall back on where
        // a start would be none either.
        let held = |value: &&Expr| {
            !(writes_arrays && inlining::is_unset(value) || inlining::is_unset_output(value))
        };
        let fallback = before.get(&name).filter(held).cloned().or_else(|| {
            // Inside the body of a `when` of a model, a variable a
            // branch leaves alone keeps the value it had - which at
            // an event is `pre` of it, not what its type starts at.
            // The two readings differ everywhere after the first
            // event, and taking the type's start is how a digital
            // gate's `y_auxiliary` came out of the delay's `if` as
            // zero: the branch that assigns it is the one that did
            // not fire, and zero is a logic value no table has, so
            // `AndTable` further on answered with no number at all.
            // The `if` written among equations already reads this
            // way - `equations.rs` builds `pre(target)` for a branch
            // that says nothing about a name - and the two roads to
            // an event should not disagree about what holding a
            // value means.
            if inside_when() && !name.contains('[') {
                return Some(Expr::Call("pre".to_string(), vec![Expr::Ref(name.clone())]));
            }
            // And an element of the model's own array the same way: a
            // buffer written at a place the run settles, `buf[iTick] :=
            // u` under `if iTick <= ns`, leaves every element alone in
            // the branch not taken, and each keeps what it held.
            if (inside_when() || record_fields::held_between_events(&name, registry, scope))
                && !in_function_body()
                && std::env::var_os("OXIDELICA_NO_RUN_TIME_PLACE").is_none()
                && sizes.contains_key(name.split('[').next().unwrap_or(&name))
                && registry
                    .get(scope)
                    .is_some_and(|class| class.kind != ClassKind::Function)
            {
                return Some(Expr::Call("pre".to_string(), vec![Expr::Ref(name.clone())]));
            }
            // A field of a record inside a record is no value to invent: the
            // record written whole in one branch was refused before its
            // fields had names of their own, and still is.
            let inside_a_record = name.rsplit_once('.').is_some_and(|(held, _)| {
                held.contains('.') && record_at(held, registry, scope, imports).is_some()
            });
            let start = match inside_a_record && in_function_body() {
                true => None,
                false => record_fields::starts_at(&name, registry, scope),
            };
            let Some(start) = start else {
                // An element of a discrete array in the algorithm of a
                // model, outside any function: it enters the section
                // holding `pre` of itself, which is what the language
                // says a discrete variable of an algorithm starts from.
                // Asked only where nothing above answered - an array
                // has no start here at all - so what ran before reads
                // what it read. `Digital.Registers.DFFR` writes
                // `nextstate[i]` under `if change(clock) or
                // change(reset)` and reads the whole array after it.
                if loop_exit_open()
                    && !in_function_body()
                    && record_fields::held_between_events(&name, registry, scope)
                {
                    return Some(Expr::Call("pre".to_string(), vec![Expr::Ref(name.clone())]));
                }
                return None;
            };
            // A flag costs nothing to give a start to: it
            // decides a branch rather than being folded
            // into arithmetic, so it cannot grow the value
            // the way a run of numbers can. Neither does a
            // string: it is settled before the run and has
            // no place in the arithmetic at all.
            let is_flag = matches!(start, Expr::Bool(_) | Expr::Str(_));
            if writes_arrays && !is_flag {
                return None;
            }
            Some(start)
        });
        let mut value = match outcomes.last() {
            // A trailing `else` supplies the last value.
            Some((None, local)) => local.get(&name).filter(held).cloned().or(fallback.clone()),
            _ => fallback.clone(),
        };
        for (condition, local) in outcomes.iter().rev() {
            let Some(condition) = condition else { continue };
            let taken = local
                .get(&name)
                .filter(held)
                .cloned()
                .or_else(|| fallback.clone());
            match (taken, value) {
                (Some(taken), Some(otherwise)) => {
                    value = Some(Expr::If(
                        std::sync::Arc::new(condition.clone()),
                        std::sync::Arc::new(taken),
                        std::sync::Arc::new(otherwise),
                    ));
                }
                _ => {
                    return Err(one_branch_only(&name, registry, scope));
                }
            }
        }
        let Some(value) = value else {
            return Err(one_branch_only(&name, registry, scope));
        };
        // A merged value that comes to a number is kept as one. Inside
        // a `while` this is what stops the branches piling up: the
        // loop counter of a search comes out of the `if` as a nest of
        // conditions, and the next round's head cannot be decided
        // through it.
        let value = match settled_truth(&value, consts, &texts_in_view()) {
            Some(number) if fold => settled_as(&value, number),
            _ => value,
        };
        bindings.insert(name, value);
    }
    Ok(None)
}

/// Take apart, on every side of an `if`, the whole binding of an array
/// that some side binds element by element. An array whose shape is not
/// known, or whose whole value does not come to that many elements, is
/// left as it was.
fn split_whole_arrays(
    before: &mut HashMap<String, Expr>,
    outcomes: &mut [(Option<Expr>, HashMap<String, Expr>)],
    sizes: &HashMap<String, Vec<i64>>,
) -> Vec<String> {
    let mut by_element: HashSet<String> = HashSet::new();
    for map in std::iter::once(&*before).chain(outcomes.iter().map(|(_, l)| l)) {
        for name in map.keys() {
            if let Some((whole, _)) = name.split_once('[') {
                if sizes.contains_key(whole) {
                    by_element.insert(whole.to_string());
                }
            }
        }
    }
    fn leaves(expr: &Expr, out: &mut Vec<Expr>) {
        match expr {
            Expr::Array(items) => items.iter().for_each(|i| leaves(i, out)),
            one => out.push(one.clone()),
        }
    }
    // A whole value as one item per element. An earlier merge leaves
    // `if c then {3, 4} else pre(m)`, which is no list on its face but
    // is one element by element: each arm is taken apart and the
    // condition put over every element, and `pre` of the whole array
    // is `pre` of each element. What cannot be taken apart this way
    // answers None and the binding stays as it was.
    fn elementwise(expr: &Expr, name: &str, tuples: &[Vec<i64>]) -> Option<Vec<Expr>> {
        match expr {
            Expr::Array(_) => {
                let mut items = Vec::new();
                leaves(expr, &mut items);
                (items.len() == tuples.len()).then_some(items)
            }
            Expr::If(c, a, b) => {
                let a = elementwise(a, name, tuples)?;
                let b = elementwise(b, name, tuples)?;
                Some(
                    a.into_iter()
                        .zip(b)
                        .map(|(a, b)| {
                            Expr::If(c.clone(), std::sync::Arc::new(a), std::sync::Arc::new(b))
                        })
                        .collect(),
                )
            }
            Expr::Call(f, args)
                if f == "pre" && matches!(args.as_slice(), [Expr::Ref(n)] if n == name) =>
            {
                Some(
                    tuples
                        .iter()
                        .map(|at| {
                            Expr::Call("pre".to_string(), vec![Expr::Ref(element_name(name, at))])
                        })
                        .collect(),
                )
            }
            _ => None,
        }
    }
    let split = |map: &mut HashMap<String, Expr>, name: &str, shape: &[i64]| -> bool {
        let Some(whole) = map.get(name) else {
            return false;
        };
        let tuples = index_tuples(shape);
        let Some(items) = elementwise(whole, name, &tuples) else {
            return false;
        };
        if tuples.len() != items.len() {
            return false;
        }
        map.remove(name);
        for (indices, item) in tuples.into_iter().zip(items) {
            map.entry(element_name(name, &indices)).or_insert(item);
        }
        true
    };
    let mut taken_apart = Vec::new();
    for name in by_element {
        let Some(shape) = sizes.get(&name) else {
            continue;
        };
        let mut any = split(before, &name, shape);
        for (_, local) in outcomes.iter_mut() {
            any |= split(local, &name, shape);
        }
        if any {
            taken_apart.push(name);
        }
    }
    taken_apart.sort();
    taken_apart
}

thread_local! {
    /// The specialized copies of functions that were handed another
    /// function as an argument.
    ///
    /// A function value has one sink in this language - an argument -
    /// so a receiver handed one can be copied with that input
    /// replaced by ordinary numeric ones. The copies belong to the
    /// model being flattened rather than to any library, and the road
    /// from where they are made to where the model collects its
    /// functions runs through signatures that have no business
    /// carrying a second registry.
    static SPECIALIZED: RefCell<HashMap<String, ClassDef>> = RefCell::new(HashMap::new());
}

/// Keep a specialized copy where the rest of the pass can find it.
pub(super) fn remember_specialization(copy: ClassDef) {
    SPECIALIZED.with(|held| held.borrow_mut().insert(copy.name.clone(), copy));
}

/// A specialized copy by name, if one was made.
pub(super) fn specialization(name: &str) -> Option<ClassDef> {
    SPECIALIZED.with(|held| held.borrow().get(name).cloned())
}

/// What a redeclaration filled in, by the instance it was gathered for
/// and a name: the class the alias resolved to, or the alias itself.
type FilledAt = HashMap<(String, String), Vec<(String, Expr)>>;

thread_local! {
    /// Inputs a redeclaration filled in on the function it named.
    ///
    /// `redeclare function f = g(a = 1)` is partial application
    /// written where a declaration goes: `g` is called with one
    /// argument and takes two. The alias is a pair of names with
    /// nowhere to carry the rest, and the road from where it is
    /// resolved to where a call is inlined runs through signatures
    /// that have no business carrying modifiers.
    static FILLED_INPUTS: RefCell<HashMap<String, Vec<(String, Expr)>>> =
        RefCell::new(HashMap::new());

    /// The same, filed under where it was written as well as what it
    /// names: the instance whose aliases were being gathered, and the
    /// class the alias resolved to.
    ///
    /// A model's parameters belong to one component, not to every
    /// component of the class. `Pipe p(redeclare model FlowModel =
    /// Flow(k = 2)); Pipe q;` gives `p.f` its `k` and says nothing
    /// about `q.f`; filed under `Flow` alone, the `k` reached both.
    /// The aliases of a class are gathered at the very prefix its
    /// components are then instantiated under, so the pair is the
    /// whole of what the reader has to match.
    static FILLED_AT: RefCell<FilledAt> = RefCell::new(HashMap::new());

    /// The same again, by the name of the alias rather than by the
    /// class it resolved to. A redeclaration handed down names the
    /// alias - `Pipe p(redeclare model FlowModel = F2)` inside a class
    /// that was given `redeclare model F2 = Flow(k = 2)` - and what F2
    /// filled in has to travel with it into `p`, where the table above
    /// is asked under `p`'s own prefix.
    static FILLED_BY_ALIAS: RefCell<FilledAt> = RefCell::new(HashMap::new());

    /// What a package alias wrote on the package it names.
    ///
    /// `package Medium = MoistAir(extraPropertiesNames = {"CO2"})`
    /// names a package and gives one of its constants a value in the
    /// same breath. Kept apart from the redeclaration store above
    /// because the two are not the same statement: a redeclaration
    /// replaces a class that a base declared, and what it writes is
    /// read where a call is inlined; an alias names a class for this
    /// model, and what it writes belongs to that package's own
    /// constants. Mixing them made a `redeclare package Medium =
    /// Oil(rho = 3)` overrule the `rho` Oil declares for itself.
    static ALIAS_MODIFIERS: RefCell<HashMap<String, Vec<(String, Expr)>>> =
        RefCell::new(HashMap::new());
}

/// Remember what a package alias wrote on the package it names.
pub(super) fn remember_alias_modifiers(named: &str, written: Vec<(String, Expr)>) {
    ALIAS_MODIFIERS.with(|held| held.borrow_mut().insert(named.to_string(), written));
}

/// What a package alias wrote on this package, if anything.
pub(super) fn alias_modifiers(named: &str) -> Option<Vec<(String, Expr)>> {
    ALIAS_MODIFIERS.with(|held| held.borrow().get(named).cloned())
}

/// Forget what the flattening before wrote: the specialized copies,
/// the inputs its redeclarations filled in and what its aliases wrote
/// on their packages all belong to that model.
///
/// `OXIDELICA_KEEP_MODEL_TABLES=1` keeps them across models, as before,
/// so that one binary can be measured both ways.
pub(super) fn forget_what_one_model_wrote() {
    if !model_tables_forgotten() {
        return;
    }
    SPECIALIZED.with(|held| held.borrow_mut().clear());
    FILLED_INPUTS.with(|held| held.borrow_mut().clear());
    FILLED_AT.with(|held| held.borrow_mut().clear());
    FILLED_BY_ALIAS.with(|held| held.borrow_mut().clear());
    ALIAS_REDECLARES.with(|held| held.borrow_mut().clear());
    FILLED_DISAGREE.with(|held| held.borrow_mut().clear());
    ALIAS_MODIFIERS.with(|held| held.borrow_mut().clear());
}

/// Whether a flattening starts from empty tables. See
/// [`forget_what_one_model_wrote`].
pub(super) fn model_tables_forgotten() -> bool {
    std::env::var("OXIDELICA_KEEP_MODEL_TABLES").as_deref() != Ok("1")
}

thread_local! {
    /// What an alias of the instance at a prefix redeclares inside the
    /// class it stands for, by the prefix and the name of the alias.
    static ALIAS_REDECLARES: RefCell<HashMap<(String, String), Vec<Redeclare>>> =
        RefCell::new(HashMap::new());
}

/// Remember what the alias `alias` of the instance at `prefix`
/// redeclares inside its target. Nothing is remembered as well: the
/// name may have stood for another class a moment ago.
pub(super) fn remember_alias_redeclares(alias: &str, prefix: &str, inside: Vec<Redeclare>) {
    ALIAS_REDECLARES.with(|held| {
        held.borrow_mut()
            .insert((prefix.to_string(), alias.to_string()), inside)
    });
}

/// What the alias `alias` of the instance at `prefix` redeclares inside
/// the class it stands for; nothing where it is no alias.
pub(super) fn alias_redeclares_at(alias: &str, prefix: &str) -> Vec<Redeclare> {
    ALIAS_REDECLARES.with(|held| {
        held.borrow()
            .get(&(prefix.to_string(), alias.to_string()))
            .cloned()
            .unwrap_or_default()
    })
}

/// Remember what a redeclaration filled in on a class, gathered for
/// the instance at `prefix`.
pub(super) fn remember_filled_inputs(
    named: &str,
    alias: &str,
    prefix: &str,
    filled: Vec<(String, Expr)>,
) {
    FILLED_BY_ALIAS.with(|held| {
        held.borrow_mut()
            .insert((prefix.to_string(), alias.to_string()), filled.clone())
    });
    FILLED_AT.with(|held| {
        held.borrow_mut()
            .insert((prefix.to_string(), named.to_string()), filled.clone())
    });
    let before =
        FILLED_INPUTS.with(|held| held.borrow_mut().insert(named.to_string(), filled.clone()));
    if before.is_some_and(|before| before != filled) {
        FILLED_DISAGREE.with(|seen| seen.borrow_mut().insert(named.to_string()));
    }
}

/// What a redeclaration filled in on this class for the components of
/// the instance at `prefix`, if anything.
///
/// `OXIDELICA_FILLED_BY_CLASS=1` answers by the class alone, as before,
/// so that one binary can be measured both ways.
pub(super) fn filled_inputs_at(named: &str, prefix: &str) -> Option<Vec<(String, Expr)>> {
    if filled_by_class() {
        return filled_inputs(named);
    }
    FILLED_AT.with(|held| {
        held.borrow()
            .get(&(prefix.to_string(), named.to_string()))
            .cloned()
    })
}

/// What a redeclaration filled in through the alias `alias` of the
/// instance at `prefix`, if anything. Nothing under
/// `OXIDELICA_FILLED_BY_CLASS=1`, where the class alone answers.
pub(super) fn filled_by_alias_at(alias: &str, prefix: &str) -> Option<Vec<(String, Expr)>> {
    if filled_by_class() {
        return None;
    }
    FILLED_BY_ALIAS.with(|held| {
        held.borrow()
            .get(&(prefix.to_string(), alias.to_string()))
            .cloned()
    })
}

/// What is said of an output that only some roads through a body assign.
pub(super) const UNSET_ON_A_ROAD: &str = "is an output that not every road assigns";

/// The refusal owed to a name only one branch of an `if` gives a value.
fn one_branch_only(name: &str, registry: &HashMap<&str, &ClassDef>, scope: &str) -> String {
    match record_fields::unset_output(name, registry, scope) {
        true => format!("`{name}` of `{scope}` {UNSET_ON_A_ROAD}"),
        false => {
            format!("`{name}` is assigned in one branch only and has no value before the `if`")
        }
    }
}

/// Whether the alias `alias` of the instance being built, standing for
/// `target`, was given nothing beside the name.
pub(super) fn nothing_written_on(alias: &str, target: &str) -> bool {
    let here = INSTANCE.with(|held| held.borrow().last().cloned());
    let here = here.unwrap_or_default();
    filled_by_alias_at(alias, &here).is_none_or(|filled| filled.is_empty())
        && alias_redeclares_at(alias, &here).is_empty()
        && alias_modifiers(target).is_none_or(|written| written.is_empty())
        && match filled_inputs_at(target, &here) {
            // This instance says it fills nothing in, whatever another does.
            Some(own) if !super::arrays::handed_values_left() => own.is_empty(),
            _ => filled_inputs(target).is_none_or(|filled| filled.is_empty()),
        }
}

/// Whether only a plain number goes along with a function put in place of
/// another, and neither `-4` nor `2*3`: `OXIDELICA_HANDED_NUMBERS_PLAIN=1`.
fn handed_numbers_plain() -> bool {
    static PLAIN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PLAIN.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_NUMBERS_PLAIN").is_some())
}

fn is_a_literal(value: &Expr) -> bool {
    matches!(value, Expr::Number(_) | Expr::Bool(_))
}

/// Whether a value is worked out of numbers alone, and so means the same
/// wherever it is read.
fn reads_no_name(value: &Expr) -> bool {
    !handed_numbers_plain()
        && match value {
            Expr::Neg(inner) => is_a_literal(inner) || reads_no_name(inner),
            Expr::Bin(_, a, b) => [a, b]
                .iter()
                .all(|side| is_a_literal(side) || reads_no_name(side)),
            _ => false,
        }
}

/// The numbers and the like the alias `alias` of the instance being built
/// gives the inputs of the function it stands for, where it writes nothing
/// else beside them. A value that reads a name is not one of them: the name
/// belongs to whoever wrote it.
pub(super) fn literals_written_on(alias: &str) -> Option<Vec<(String, Expr)>> {
    let here = INSTANCE.with(|held| held.borrow().last().cloned());
    let here = here.unwrap_or_default();
    filled_by_alias_at(alias, &here)
        .filter(|filled| !filled.is_empty() && alias_redeclares_at(alias, &here).is_empty())
        .filter(|filled| {
            filled.iter().all(|(name, value)| {
                !name.contains('.') && (is_a_literal(value) || reads_no_name(value))
            })
        })
}

/// Whether filled inputs are answered by the class alone, as before
/// they were filed under the instance that wrote them.
fn filled_by_class() -> bool {
    std::env::var("OXIDELICA_FILLED_BY_CLASS").as_deref() == Ok("1")
}

/// What a redeclaration filled in on this function, if anything.
pub(super) fn filled_inputs(named: &str) -> Option<Vec<(String, Expr)>> {
    FILLED_INPUTS.with(|held| held.borrow().get(named).cloned())
}

thread_local! {
    /// The prefix of the instance whose class is being built, innermost
    /// last. A body inlined into an equation is inlined on behalf of
    /// that instance, and what its aliases filled in is filed under it.
    static INSTANCE: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };

    /// The functions two aliases of one model filled in differently.
    /// The table by class keeps one writer, so for these it holds the
    /// last and says nothing true about the others.
    static FILLED_DISAGREE: RefCell<std::collections::HashSet<String>> =
        RefCell::new(std::collections::HashSet::new());
}

/// The instance at `prefix` is being built while this stands.
pub(super) struct BuildingInstance;

impl BuildingInstance {
    pub(super) fn at(prefix: &str) -> Self {
        INSTANCE.with(|held| held.borrow_mut().push(prefix.to_string()));
        BuildingInstance
    }
}

impl Drop for BuildingInstance {
    fn drop(&mut self) {
        INSTANCE.with(|held| {
            held.borrow_mut().pop();
        });
    }
}

/// Remember that the alias of the instance at `prefix` names this
/// function and fills nothing in.
///
/// The absence has to be written down: `P p(redeclare function f =
/// g(a = 2)); P q;` leaves `q.f` as plain `g`, and with nothing filed
/// under `q` the reading fell through to the table by class and found
/// `p`'s `a = 2` - a silent wrong number, `q.y = 4` where `2` was
/// meant.
pub(super) fn remember_nothing_filled(named: &str, prefix: &str) {
    FILLED_AT.with(|held| {
        held.borrow_mut()
            .entry((prefix.to_string(), named.to_string()))
            .or_default();
    });
}

/// What a redeclaration filled in on the function being inlined, read
/// for the instance the inlining is done on behalf of.
///
/// The instance's own filing answers first, and an empty one means the
/// alias filled nothing in. Where the instance has no filing at all -
/// a call reaching the function through another instance, as
/// `world.gravityAcceleration` is reached from every body - the table
/// by class answers, but only while every alias of the model that
/// filled the function in said the same: where they disagree there is
/// no telling whose values were meant, and a refusal is owed rather
/// than the last writer's numbers.
///
/// `OXIDELICA_FILLED_INPUTS_BY_CLASS=1` reads the table by class alone,
/// as before, so that one binary gives both numbers.
pub(super) fn filled_inputs_for_call(named: &str) -> Result<Option<Vec<(String, Expr)>>, String> {
    if filled_inputs_by_class() {
        return Ok(filled_inputs(named));
    }
    let here = INSTANCE.with(|held| held.borrow().last().cloned());
    if let Some(prefix) = here {
        let own = FILLED_AT.with(|held| {
            held.borrow()
                .get(&(prefix.clone(), named.to_string()))
                .cloned()
        });
        if let Some(own) = own {
            return Ok((!own.is_empty()).then_some(own));
        }
    }
    let Some(held) = filled_inputs(named) else {
        return Ok(None);
    };
    if FILLED_DISAGREE.with(|seen| seen.borrow().contains(named)) {
        return Err(format!(
            "function `{named}` has inputs filled in differently by two \
             redeclarations, and the call is not made from either"
        ));
    }
    Ok(Some(held))
}

/// Whether filled inputs of a call are read by the class alone, as
/// before they were read for the instance the call is made from.
fn filled_inputs_by_class() -> bool {
    std::env::var("OXIDELICA_FILLED_INPUTS_BY_CLASS").as_deref() == Ok("1")
}

/// Whether the range of a `for` statement has the constants of its
/// scope put in before it is counted. `OXIDELICA_NO_LOOP_CONSTANTS`
/// closes the road, so that one binary gives both numbers.
fn loop_constants_open() -> bool {
    std::env::var_os("OXIDELICA_NO_LOOP_CONSTANTS").is_none()
}

/// Whether a call standing as a statement has its arguments read
/// before the body's bindings are put in, as it did before.
/// `OXIDELICA_STATEMENT_ARGS_LATE` is kept so that one binary gives
/// both numbers.
fn statement_args_late() -> bool {
    std::env::var_os("OXIDELICA_STATEMENT_ARGS_LATE").is_some()
}

/// Whether a scalar String argument of a call standing as a statement
/// is handed on as written rather than through the array layer.
/// `OXIDELICA_NO_STRING_ARGS` closes the road, so that one binary gives
/// both numbers.
fn string_args_open() -> bool {
    std::env::var_os("OXIDELICA_NO_STRING_ARGS").is_none()
}

/// Whether the outputs of a call filling several targets are handed on
/// without the body's bindings applied to the names the inlining made,
/// as before. `OXIDELICA_NO_TUPLE_REBIND` is kept so that one binary
/// gives both numbers.
fn tuple_outputs_unbound() -> bool {
    std::env::var_os("OXIDELICA_NO_TUPLE_REBIND").is_some()
}

/// [`substitute_refs`], leaving alone the names in `settled`.
fn substitute_refs_but(
    expr: &Expr,
    map: &HashMap<String, Expr>,
    settled: &HashSet<String>,
) -> Expr {
    match expr {
        Expr::Ref(name) if settled.contains(name) => expr.clone(),
        Expr::Ref(name) => map.get(name).cloned().unwrap_or_else(|| expr.clone()),
        Expr::Comprehension(body, by, over) if !super::names::loops_take_the_name() => {
            super::names::under_its_own_name(
                body,
                by,
                map,
                substitute_refs_but(over, map, settled),
                &|body, map| substitute_refs_but(body, map, settled),
            )
        }
        _ => expr.map_children(&mut |child| substitute_refs_but(child, map, settled)),
    }
}

/// `OXIDELICA_RESUBSTITUTE_ALL=1` applies a body's bindings a second
/// time to every name after expansion, as before, so that one binary
/// can be measured both ways.
fn resubstitute_all() -> bool {
    std::env::var_os("OXIDELICA_RESUBSTITUTE_ALL").is_some()
}

/// `OXIDELICA_RESUBSTITUTE_CONDITION=1` applies a branch's bindings a
/// second time to every name of an `if` condition after expansion, as
/// before, so that one binary can be measured both ways.
fn resubstitute_condition() -> bool {
    std::env::var_os("OXIDELICA_RESUBSTITUTE_CONDITION").is_some()
}

/// A name bound to an empty literal, written back as the `fill` that
/// says its whole shape. Substituted in as itself, an empty array is
/// `{}`, and `{}` has no first element to read the rest of its shape
/// from: a matrix of no rows and three columns handed to a body was
/// asked its width and answered as a vector, and handed on again it
/// reached `dgesvd` as `[0]`. The name still stands here, and the
/// table under it still says every axis; a `fill` written in place is
/// what every reader of lengths already understands. Only for the
/// empty: a value with something in it says its own shape.
fn sizes_of_the_empty(
    expr: &Expr,
    bindings: &HashMap<String, Expr>,
    sizes: &HashMap<String, Vec<i64>>,
) -> Expr {
    if let Expr::Ref(held) = expr {
        let empty = matches!(bindings.get(held), Some(Expr::Array(items)) if items.is_empty());
        if let (true, Some(shape)) = (empty, sizes.get(held).filter(|shape| shape.len() > 1)) {
            let mut args = vec![Expr::Number(0.0)];
            args.extend(shape.iter().map(|length| Expr::Number(*length as f64)));
            return Expr::Call("fill".to_string(), args);
        }
        return expr.clone();
    }
    expr.map_children(&mut |child| sizes_of_the_empty(child, bindings, sizes))
}

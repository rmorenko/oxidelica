//! The array layer: values with a shape, and what may be done to
//! them before everything drops to scalars.

use super::builtins::{folded_over_an_array, shaped_by_a_builtin};
use super::shapes::*;
use super::*;

thread_local! {
    /// What an expression came to while one class is being
    /// instantiated. Held for exactly that long: see `expand`.
    pub(super) static EXPANDED: std::cell::RefCell<HashMap<String, Result<Value, String>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Expand an expression into scalars, keeping the array structure while
/// it is needed and dropping to the scalar path for everything else.
pub(super) fn expand(
    expr: &Expr,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Value, String> {
    if depth == 0 {
        // The refusal at the ceiling names the node it stood on, which is a
        // leaf of the deep chain; the root is what a reader can find.
        return expand_at(expr, shapes, registry, scope, imports, 0).map_err(|why| {
            match why.contains(NO_BOTTOM)
                && why.contains("nested deeper")
                && !why.contains(", under ")
            {
                true => format!("{why}, under {}", sketch(expr)),
                false => why,
            }
        });
    }
    expand_at(expr, shapes, registry, scope, imports, depth)
}

fn expand_at(
    expr: &Expr,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Value, String> {
    crate::work::tick(crate::work::Step::Expanded);
    if depth > MAX_DEPTH {
        // A last resort before refusing, the same one `resolve` takes,
        // and gated the same way: only while a parameter is being
        // settled, where a number is the whole of what is wanted and no
        // run stands behind it. An equation's deep expression is meant
        // to stand for the run to walk, so folding it here ungated cost
        // six models; the parameter mark is what tells the two apart.
        if super::constants::SETTLING_PARAMETER.with(|on| on.get()) {
            if let Some(number) = settled_by(expr, shapes).filter(|n| n.is_finite()) {
                return Ok(Value::Scalar(Expr::Number(number)));
            }
        }
        return Err(format!(
            "an expression {NO_BOTTOM}, nested deeper than the compiler follows: {}",
            sketch(expr)
        ));
    }
    // What an expression comes to is asked over and over: a multibody
    // model builds an orientation from the same handful of names in
    // every equation of a body, and walks it whole each time.
    // Measured on `DoublePendulum`: forty million expansions, and
    // within one class's instantiation only 641 distinct questions -
    // the other thirty-five million are the same question again.
    //
    // The bracket is what makes the key simple. While one class is
    // being instantiated its parameters do not move, which is the
    // same invariant `Inlined::open` was written for, so the table
    // lives exactly that long and is cleared on the same beat. Inside
    // it an expression and a scope are the whole of the question -
    // the shapes and numbers in view belong to the class being built,
    // and the class being built is what the bracket holds still.
    //
    // Not at the top: a caller may hand different shapes in per call
    // (`loop_vars` above all), and those callers are the ones asking
    // at depth nothing.
    // The mark belongs to the key beside the scope: one expression
    // asked under two media is two answers, and the mark is what
    // tells them apart everywhere else in this flattener.
    // Only for an expression worth remembering. A name, a number or
    // a subscript is answered in a few instructions, and building a
    // key for one costs more than the answer - it is the built-up
    // arithmetic of an orientation that is asked a hundred thousand
    // times and walked whole each time.
    let worth_it = matches!(
        expr,
        Expr::Bin(..) | Expr::Call(..) | Expr::If(..) | Expr::Array(_) | Expr::Elementwise(..)
    );
    let remembering = depth > 0 && worth_it && shapes.loop_vars.is_empty();
    let key = match remembering {
        false => None,
        true => {
            // And the shapes of the names this expression writes: a
            // value worked out inside another class - `Root r(s =
            // anyT(suspend.reset))` - reads a run of ports the class
            // above knows about and this one does not, so the same
            // written expression under two tables is two answers.
            // Only the names in hand, never the table itself: hashing
            // thousands of entries per asking is the cost this is
            // meant to remove.
            let mut key = format!("{scope}|{}|{expr:?}", super::inlining::asked_as_mark());
            let mut named: Vec<&str> = Vec::new();
            expr.for_each(&mut |inner| {
                if let Expr::Ref(name) = inner {
                    named.push(name.as_str());
                }
            });
            named.sort_unstable();
            named.dedup();
            for name in named {
                if let Some(shape) = shapes.sizes.get(name) {
                    key.push_str(&format!("|{name}{shape:?}"));
                }
                // A member walked off an array - `suspend.reset`
                // where `suspend` is the run - is not in the table
                // under the name written, so the array it belongs to
                // is asked for as well.
                else if let Some((array, _)) = member_of_array(name, shapes.sizes) {
                    key.push_str(&format!("|{name}@{:?}", shapes.sizes[array]));
                }
                if let Some(record) = shapes.records.get(name) {
                    key.push_str(&format!("|{name}:{record}"));
                }
            }
            Some(key)
        }
    };
    // And which state of the files is asked, once the body has changed
    // any - but only of an expression that calls a function, since no
    // other can read one. A sum built up beside a `print` in a loop is
    // the same sum whatever was printed, and it is these remembered
    // answers that keep it above the depth this layer follows: asked
    // anew after every line, the colour map's column ran out of it.
    let files_before = super::files::number();
    let key = key.map(|mut key| {
        if files_before != 0 && calls_a_function(expr, registry, scope, imports) {
            key.push_str(&format!("|files{files_before}"));
        }
        key
    });
    if let Some(key) = &key {
        if let Some(held) = EXPANDED.with(|held| held.borrow().get(key).cloned()) {
            return held;
        }
    }
    let draws_before = super::impure::draws_made();
    let recur = |e: &Expr| expand(e, shapes, registry, scope, imports, depth + 1);
    let scalar = |e: &Expr| -> Result<Value, String> {
        Ok(Value::Scalar(resolve(
            e,
            shapes.loop_vars,
            shapes.consts,
            shapes.sizes,
            registry,
            scope,
            imports,
            depth + 1,
        )?))
    };

    let constant_here = |e: &Expr| -> Option<f64> { settled_by(e, shapes) };
    let answer = (|| -> Result<Value, String> {
        Ok(match expr {
            Expr::Array(items) => Value::Array(
                items
                    .iter()
                    .map(&recur)
                    .collect::<Result<Vec<_>, String>>()?,
            ),
            // A range is a vector whose bounds the compiler can see.
            Expr::Range(a, step, b) => {
                let scalar_of = |e: &Expr| -> Result<f64, String> {
                    let resolved = recur(e)?.scalar()?;
                    constant_here(&resolved).ok_or_else(|| {
                        format!(
                            "{UNDECIDABLE_LOOP}: a range needs bounds the compiler can see, \
                         and {} is not one",
                            crate::flatten::names::sketch(&resolved)
                        )
                    })
                };
                let (from, to) = (scalar_of(a)?, scalar_of(b)?);
                let step = match step {
                    Some(step) => scalar_of(step)?,
                    None => 1.0,
                };
                if step == 0.0 {
                    return Err("a range cannot step by zero".to_string());
                }
                let count = ((to - from) / step + 1e-9).floor() as i64 + 1;
                Value::Array(
                    (0..count.max(0))
                        .map(|i| Value::Scalar(Expr::Number(from + i as f64 * step)))
                        .collect(),
                )
            }
            // `{expr for i in range}` unrolls with the iterator bound.
            Expr::Comprehension(body, variable, range) => {
                let Value::Array(items) = recur(range)? else {
                    return Err(format!("`{variable}` needs an array to iterate over"));
                };
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    let value = constant_here(&item.scalar()?).ok_or_else(|| {
                        format!("the range of `{variable}` must be constant at compile time")
                    })?;
                    let mut loop_vars = shapes.loop_vars.clone();
                    loop_vars.insert(variable.clone(), value);
                    let inner = Shapes {
                        sizes: shapes.sizes,
                        loop_vars: &loop_vars,
                        consts: shapes.consts,
                        // The names inside the comprehension are the
                        // names outside it: `{real(v[k]*conj(i[k]))
                        // for k in 1:m}` is how the quasi-static
                        // libraries write power, and `v` is a
                        // `Complex[m]` of the class holding it. Worked
                        // out against an empty table the product of two
                        // phasors was arithmetic on two names, and the
                        // function it was handed to had nothing to bind
                        // its record input to - which surfaced far away
                        // as an unknown variable out of that function's
                        // own body.
                        records: shapes.records,
                    };
                    out.push(expand(body, &inner, registry, scope, imports, depth + 1)?);
                }
                Value::Array(out)
            }
            // `[a, b; c, d]`: every part is a matrix, and they are joined
            // side by side within a row and one row under another. A
            // scalar is one by one; a vector of n is n rows of one - a
            // column, which is what makes `[v; 0]` a vector one longer
            // rather than two rows of different widths.
            Expr::MatrixRows(rows) => {
                // A matrix bracket holding one part, and that part an
                // array of three dimensions or more, is not a matrix
                // being built: it is a list an author wrapped in the
                // other bracket. The digital tristate tables are
                // written that way - `Buf3sTable[S, R, R]` is
                // `[{{{...}}}]`, ten by four by four - and reading it
                // as rows and columns loses the third dimension, since
                // a cell of a matrix is a scalar. The value inside is
                // already the shape declared, so it is handed over
                // whole rather than taken apart and put back flat.
                if let [row] = &rows[..] {
                    if let [only] = &row[..] {
                        let value = recur(only)?;
                        if deep_matrix_open() && value.shape().len() >= 3 {
                            return Ok(value);
                        }
                        // One part and nothing to join it to: the
                        // block it makes is the matrix, which is what
                        // the general path below would build for it.
                        return Ok(Value::Array(
                            as_block(value)?
                                .into_iter()
                                .map(|row| {
                                    Value::Array(row.into_iter().map(Value::Scalar).collect())
                                })
                                .collect(),
                        ));
                    }
                }
                let mut out_rows: Vec<Vec<Expr>> = Vec::new();
                for row in rows {
                    let mut blocks: Vec<Vec<Vec<Expr>>> = Vec::new();
                    for item in row {
                        blocks.push(as_block(recur(item)?)?);
                    }
                    let height = blocks.first().map_or(0, |block| block.len());
                    if blocks.iter().any(|block| block.len() != height) {
                        return Err(
                            "the parts of one row of a matrix must be equally tall".to_string()
                        );
                    }
                    for line in 0..height {
                        let mut cells = Vec::new();
                        for block in &blocks {
                            cells.extend(block[line].iter().cloned());
                        }
                        out_rows.push(cells);
                    }
                }
                let width = out_rows.first().map_or(0, |row| row.len());
                if out_rows.iter().any(|row| row.len() != width) {
                    return Err("the rows of a matrix must be equally wide".to_string());
                }
                Value::Array(
                    out_rows
                        .into_iter()
                        .map(|row| Value::Array(row.into_iter().map(Value::Scalar).collect()))
                        .collect(),
                )
            }
            Expr::ColonSubscript | Expr::EndSubscript => {
                return Err("`:` and `end` make sense only inside a subscript".to_string())
            }
            // A name that was declared with dimensions stands for all of its
            // elements at once - unless an iterator of the same spelling
            // is bound here: in `{phi[k] for k in 1:m}` written inside a
            // model with its own `k[3]`, the `k` is the iteration's, and
            // reading the array instead made each row three rows.
            Expr::Ref(name)
                if shapes.sizes.contains_key(name) && !shapes.loop_vars.contains_key(name) =>
            {
                elements_of(name, &shapes.sizes[name])
            }
            // `plug.pin.v` where `pin` is an array of connectors is the
            // array of their `v`. The name of the array is a prefix of the
            // name written, so the prefixes are tried longest first: with
            // arrays inside arrays, the innermost one is the one whose
            // subscript goes nearest the member.
            Expr::Ref(name) if member_of_array(name, shapes.sizes).is_some() => {
                let (array, member) = member_of_array(name, shapes.sizes).expect("just matched");
                let elements = elements_of(array, &shapes.sizes[array]);
                // The member may be an array on every element in its
                // own right: `ports.C_outflow` over ports that each
                // carry `C_outflow[nC]`. The table measured each of
                // those under its full spelling, and named one per
                // element the slice lost the inner axis - every source
                // with trace substances was refused for `[n]` against
                // `[n, 1]`.
                let measured = |each: &str| {
                    slice_member_shapes_open()
                        && shapes.sizes.contains_key(&format!("{each}.{member}"))
                };
                let mut any_measured = false;
                visit_names(&elements, &mut |each| any_measured |= measured(each));
                if any_measured {
                    // An element the table did not measure keeps its
                    // member as one name, as the reading below gives.
                    return try_map_names(&elements, &|each| {
                        let whole = Expr::Ref(format!("{each}.{member}"));
                        Some(match measured(each) {
                            true => recur(&whole),
                            false => Ok(Value::Scalar(whole)),
                        })
                    })
                    .map(|mapped| mapped.unwrap_or(elements.clone()));
                }
                map_value(&elements, &|element| match element {
                    Expr::Ref(each) => Expr::Ref(format!("{each}.{member}")),
                    other => other,
                })
            }
            // A record instance stands for its fields, in the order they
            // were declared: that is what an operator works on.
            Expr::Ref(name) if shapes.records.contains_key(name) => {
                let of = registry
                    .get(shapes.records[name].as_str())
                    .ok_or_else(|| format!("`{name}` is a record of a class that is not here"))?;
                // A field may be an array of its own - a rotation is a
                // three by three and a rate of three - so each is worked
                // out rather than named.
                Value::Array(
                    record_fields_of(registry, of, 0)
                        .into_iter()
                        .map(|field| recur(&Expr::Ref(format!("{name}.{field}"))))
                        .collect::<Result<Vec<_>, String>>()?,
                )
            }
            Expr::Neg(inner) => {
                if let Some(record) = record_class_of(inner, shapes, registry, scope, imports) {
                    return apply_operator(
                        &record,
                        "-",
                        std::slice::from_ref(inner.as_ref()),
                        shapes,
                        registry,
                        scope,
                        imports,
                        depth,
                    );
                }
                map_value(&recur(inner)?, &|e| Expr::Neg(std::sync::Arc::new(e)))
            }
            // A logical operator is worked out here rather than left for
            // the scalar path, because its sides may still be things only
            // this pass can settle: `size(b, 1) > 0 and max(b)` asks the
            // length and the largest of a vector, and both answers are
            // scalars once they have been looked at with the shapes to
            // hand. Left to the scalar path the vector arrives whole and
            // is refused for being an array.
            // `not` over an array is the array of the negations, as 10.6.7
            // says of the element-wise operators: `fire_n = not fire_p` of
            // the space vector modulation was refused for being an array.
            Expr::Not(inner) => match std::env::var_os("OXIDELICA_NO_ARRAY_NOT") {
                None => map_value(&recur(inner)?, &|e| Expr::Not(std::sync::Arc::new(e))),
                Some(_) => Value::Scalar(Expr::Not(std::sync::Arc::new(recur(inner)?.scalar()?))),
            },
            // A left side that is already settled decides the operator,
            // and the right is not looked at: `size(b, 1) > 0 and min(b)`
            // is the library's guard for an empty `b`, and expanding
            // `min(b)` behind a false guard refuses an empty reduction
            // the model never asks for.
            Expr::And(l, r) => {
                let left = recur(l)?.scalar()?;
                if settled_truth(&left) == Some(false) {
                    return Ok(Value::Scalar(Expr::Bool(false)));
                }
                Value::Scalar(Expr::And(
                    std::sync::Arc::new(left),
                    std::sync::Arc::new(recur(r)?.scalar()?),
                ))
            }
            Expr::Or(l, r) => {
                let left = recur(l)?.scalar()?;
                if settled_truth(&left) == Some(true) {
                    return Ok(Value::Scalar(Expr::Bool(true)));
                }
                Value::Scalar(Expr::Or(
                    std::sync::Arc::new(left),
                    std::sync::Arc::new(recur(r)?.scalar()?),
                ))
            }
            Expr::Bin(op, l, r) | Expr::Elementwise(op, l, r) => {
                // An operator on records is whatever the record says it
                // is; anything else combines element by element.
                if let Some(record) = record_class_of(expr, shapes, registry, scope, imports) {
                    return apply_operator(
                        &record,
                        operator_symbol(*op),
                        &[l.as_ref().clone(), r.as_ref().clone()],
                        shapes,
                        registry,
                        scope,
                        imports,
                        depth,
                    );
                }
                let elementwise = matches!(expr, Expr::Elementwise(_, _, _));
                let (left, right) = (recur(l)?, recur(r)?);
                if *op == BinOp::Pow
                    && !elementwise
                    && matches!(left, Value::Array(_))
                    && !crate::parser::old_array_reading()
                {
                    let exponent = match &right {
                        Value::Scalar(exponent) => const_eval(exponent, shapes.consts),
                        Value::Array(_) => None,
                    };
                    return matrix_power(&left, exponent);
                }
                combine(*op, &left, &right, elementwise)?
            }
            // A comparison of records is whatever the record's relational
            // operator says; a comparison of numbers is left for the run.
            Expr::Rel(op, l, r) => {
                if let Some(record) = record_class_of(l, shapes, registry, scope, imports)
                    .or_else(|| record_class_of(r, shapes, registry, scope, imports))
                {
                    return apply_operator(
                        &record,
                        relation_symbol(*op),
                        &[l.as_ref().clone(), r.as_ref().clone()],
                        shapes,
                        registry,
                        scope,
                        imports,
                        depth,
                    );
                }
                Value::Scalar(Expr::Rel(
                    *op,
                    std::sync::Arc::new(recur(l)?.scalar()?),
                    std::sync::Arc::new(recur(r)?.scalar()?),
                ))
            }
            Expr::If(condition, then, otherwise) => {
                let condition = recur(condition)?.scalar()?;
                // A guard on the loop variable takes its branch and
                // leaves the other alone: at the first element of a loop
                // over neighbours, `if i > 1 then x[i - 1] else 0` must
                // not go looking for `x[0]`. A condition that does not
                // mention the loop stays as it was written, parameters
                // included - folding those would nail down a value the
                // model is meant to be re-run with.
                // Inside a loop being unrolled, everything the compiler
                // can decide is part of the structure being built; outside
                // one it is a value the model may be re-run with.
                if shapes.loop_vars.is_empty() {
                    let settled = constant_here(&condition);

                    // The branch that stands is expanded first, so that
                    // its own trouble is what gets said rather than the
                    // other's.
                    let stands = settled.map(|truth| truth != 0.0);
                    let (first, second) = match stands {
                        Some(false) => (otherwise, then),
                        _ => (then, otherwise),
                    };
                    // A check a branch makes holds only when that branch
                    // is the one taken.
                    let before_first = checks_mark();
                    let first = recur(first)?;
                    checks_guarded(before_first, &condition, stands != Some(false));
                    // A branch that comes to nothing leaves no checks
                    // behind either.
                    let mark = checks_mark();
                    let second = match (recur(second), settled) {
                        (Ok(value), _) => value,
                        // Where the compiler settles the condition, the
                        // branch it does not take need not be buildable at
                        // all: the standard library asks the length of a
                        // file name only `if tableOnFile`, and that length
                        // has a body written in C. Nothing is lost - the
                        // branch is not part of this model - though a
                        // mistake in it will go unmentioned until a run
                        // that takes it.
                        (Err(_), Some(_)) => {
                            checks_rewind(mark);
                            return Ok(first);
                        }
                        (Err(trouble), None) => {
                            checks_rewind(mark);
                            return Err(trouble);
                        }
                    };
                    checks_guarded(mark, &condition, stands == Some(false));
                    let (taken, left) = match stands {
                        Some(false) => (second, first),
                        _ => (first, second),
                    };
                    // Two branches of the same shape are one value chosen
                    // as the run goes. Two of different shapes are not a
                    // value at all but a structure - the standard library
                    // builds a table one way or another way depending on
                    // whether there is anything in it - and a structure
                    // has to be settled here.
                    if taken.same_structure(&left) {
                        return zip_values(&taken, &left, &|a, b| {
                            Expr::If(
                                std::sync::Arc::new(condition.clone()),
                                std::sync::Arc::new(a.clone()),
                                std::sync::Arc::new(b.clone()),
                            )
                        });
                    }
                    let Some(truth) = settled else {
                        return Err(format!(
                            "an `if` whose branches are of shapes {:?} and {:?} decides the \
                         shape of what it stands for, so its condition has to be one the \
                         compiler can settle: {}",
                            taken.shape(),
                            left.shape(),
                            crate::flatten::names::sketch(&condition)
                        ));
                    };
                    // One branch stands and the other is dropped, so the
                    // checks it made go with it.
                    checks_rewind(mark);
                    return Ok(if truth != 0.0 { taken } else { left });
                }
                if let Some(truth) = constant_here(&condition) {
                    return if truth != 0.0 {
                        recur(then)
                    } else {
                        recur(otherwise)
                    };
                }
                let (then, otherwise) = (recur(then)?, recur(otherwise)?);
                zip_values(&then, &otherwise, &|a, b| {
                    Expr::If(
                        std::sync::Arc::new(condition.clone()),
                        std::sync::Arc::new(a.clone()),
                        std::sync::Arc::new(b.clone()),
                    )
                })?
            }
            Expr::Call(name, args) => {
                expand_call(name, args, shapes, registry, scope, imports, depth)?
            }
            // Indexing something that expands to an array picks the element:
            // this is how `a[i]` works inside a function whose `a` was bound
            // to an array literal.
            Expr::Index(base, subscripts) => {
                // A place of an eigenvalue call or of a fit held to
                // equations, everything it was handed settled, is the
                // number it comes to. Left standing it carries its whole
                // matrix into every place that reads it, and a check
                // over the roots of a polynomial raises each to a power
                // and sums them: that ran past the ceiling above, and
                // the body was refused for a pile of arithmetic over
                // three numbers. A place that is no number stays the
                // call it was, for the run to meet.
                if matches!(base.as_ref(), Expr::Call(called, _)
                    if matches!(called.as_str(), "dhseqr" | "dgglse"))
                {
                    let settled = const_eval(expr, &HashMap::new());
                    if let Some(number) = settled.filter(|n| n.is_finite()) {
                        return Ok(Value::Scalar(Expr::Number(number)));
                    }
                }
                // A subscript written after a member of an array of
                // components belongs to the member: `s.e[1]` over
                // `Src s[2]` is `{s[1].e[1], s[2].e[1]}`. Worked out
                // whole first, `s.e` is the two `e` of `s[1]` and of
                // `s[2]` one under the other, and `[1]` then picked
                // the first component's whole `e` - a wrong number
                // where the shape happened to fit, and a connect of
                // one to two where it did not.
                if let Expr::Ref(name) = base.as_ref() {
                    if member_subscripts_open() && !shapes.sizes.contains_key(name) {
                        if let Some((array, member)) = member_of_array(name, shapes.sizes) {
                            let elements = elements_of(array, &shapes.sizes[array]);
                            return try_map_names(&elements, &|each| {
                                Some(recur(&Expr::Index(
                                    std::sync::Arc::new(Expr::Ref(format!("{each}.{member}"))),
                                    subscripts.clone(),
                                )))
                            })
                            .map(|mapped| mapped.unwrap_or(elements.clone()));
                        }
                    }
                }
                // An array of records written out is worked out one
                // record at a time. A record is its fields and an array
                // is its elements, and both are the same kind of value
                // once worked out, so `{FluidConstants(molarMass = ...,
                // criticalTemperature = ...)}` - how a medium declares
                // its constants - came back as the two fields sitting
                // where the one element should be, and `[1]` picked
                // `molarMass`'s value rather than the record. The
                // written form still says which is which.
                let base_value = match base.as_ref() {
                    Expr::Array(written)
                        if !written.is_empty()
                            && written.iter().all(|item| {
                                record_class_of(item, shapes, registry, scope, imports).is_some()
                            }) =>
                    {
                        Value::Array(
                            written
                                .iter()
                                .map(&recur)
                                .collect::<Result<Vec<_>, String>>()?,
                        )
                    }
                    _ => recur(base)?,
                };
                match base_value {
                    Value::Array(_) => index_into(
                        base_value, subscripts, shapes, registry, scope, imports, depth,
                    )
                    .map_err(|why| match why.starts_with("subscript ") {
                        // A refusal about a subscript is worth little
                        // without the name it was written on: `subscript 1
                        // is outside an array of 0` said which model was
                        // refused and nothing about where to look in it.
                        true => format!(
                            "{why}, reading `{}`",
                            names::sketch(&Expr::Index(base.clone(), subscripts.clone()))
                        ),
                        false => why,
                    })?,
                    // A name subscripted by a range is a slice of it, and
                    // an empty range slices nothing: `X_default[1:nXi]`
                    // with no trace substances is the empty array, not a
                    // scalar. The name's own shape is not needed to say
                    // so - the range says it - and without this the whole
                    // `Index` went off to be resolved as a scalar, where
                    // a range is refused for being an array.
                    _ if empty_range_subscript(subscripts, shapes) => Value::Array(Vec::new()),
                    _ => scalar(expr)?,
                }
            }
            // `ac.pin[:].v` - a member read off each of the connectors a
            // slice kept. The slice is an array of names, and the member
            // goes on every one of them.
            Expr::Member(base, path) => {
                // One record's field, where the record was worked out
                // as its fields rather than named: `{FluidConstants(
                // molarMass = ..., ...)}[1].molarMass` is how a medium
                // is asked for one of its constants. The fields are in
                // the order the record declares them, so the name of
                // the field says which one - and read as a slice
                // instead, `.molarMass` went onto both of them and an
                // equation came out between one number and two.
                let value = recur(base)?;
                if let Some(of) = record_class_of(base, shapes, registry, scope, imports) {
                    if let (Some(class), Value::Array(items)) = (registry.get(of.as_str()), &value)
                    {
                        let fields = record_fields_of(registry, class, 0);
                        // A slice is an array of records, not one record
                        // worked out as its fields: `v[:].re` of two
                        // phasors is the real part of each, and read by
                        // place it was the whole of `v[1]` - a list of
                        // two counted as the two fields of one, which
                        // only failed to give a wrong number where the
                        // name of a whole record was then refused.
                        if sliced(base) && !slices_by_place() {
                            return Ok(Value::Array(
                                items
                                    .iter()
                                    .map(|item| field_of_one(item, &fields, path))
                                    .collect::<Result<Vec<_>, String>>()?,
                            ));
                        }
                        if fields.len() == items.len() {
                            if let Some(place) = fields.iter().position(|field| field == path) {
                                return Ok(items[place].clone());
                            }
                        }
                    }
                }
                match value {
                    array @ Value::Array(_) => map_value(&array, &|element| match element {
                        Expr::Ref(name) => Expr::Ref(format!("{name}.{path}")),
                        other => Expr::Member(std::sync::Arc::new(other), path.clone()),
                    }),
                    // One element of an array of components, and a
                    // member of it that is an array in its own right:
                    // `ports[1].Xi` where each port carries `Xi[nXi]`.
                    // The subscript left one name, and the table
                    // measured that name's member under its full
                    // spelling - read as a scalar, the member lost the
                    // shape the table already held, and every source of
                    // a moist medium was refused for an equation
                    // between a scalar and a vector of one.
                    Value::Scalar(Expr::Ref(name))
                        if member_shapes_open()
                            && shapes.sizes.contains_key(&format!("{name}.{path}")) =>
                    {
                        recur(&Expr::Ref(format!("{name}.{path}")))?
                    }
                    _ => scalar(expr)?,
                }
            }
            // A named argument is its value under a name, and the value
            // may be an array: `actual = f(dps_fg, ...)` is how the
            // library writes a homotopy, and the whole thing used to fall
            // through to the scalar path - taking the call inside it
            // along, where a function is inlined whole and an array is
            // bound to an input that takes one number. Expanded here, the
            // call inside reaches the hand-out that applies a scalar
            // function element by element, which is what the language
            // says it means.
            Expr::NamedArg(name, value) => map_value(&recur(value)?, &|element| {
                Expr::NamedArg(name.clone(), std::sync::Arc::new(element.clone()))
            }),
            other => scalar(other)?,
        })
    })();
    // A draw of the impure generator is another draw each time it is
    // asked, so an expression that made one is not an answer to keep.
    // Nor is one that changed a file: the change is made by the asking.
    if let Some(key) = key.filter(|_| {
        super::impure::draws_made() == draws_before && super::files::number() == files_before
    }) {
        EXPANDED.with(|held| held.borrow_mut().insert(key, answer.clone()));
    }
    answer
}

/// Whether an expression calls a function somebody wrote, rather than
/// an operator of the language.
fn calls_a_function(
    expr: &Expr,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> bool {
    let mut found = false;
    expr.for_each(&mut |inner| {
        if let Expr::Call(name, _) = inner {
            found = found || lookup(registry, name, scope, imports).is_some();
        }
    });
    found
}

/// The `actual` argument of a `homotopy` call: the one named so, or the
/// first argument given by position. Only a well-formed call answers:
/// a name the operator does not have, a name given twice, or a name for
/// a place already filled by position is left to the ordinary path,
/// which refuses it and says why.
fn homotopy_actual(arguments: &[Expr]) -> Option<Expr> {
    let by_position = arguments
        .iter()
        .filter(|argument| !matches!(argument, Expr::NamedArg(..)))
        .count();
    let mut taken = [false; 2];
    for argument in arguments {
        if let Expr::NamedArg(name, _) = argument {
            let place = match name.as_str() {
                "actual" => 0,
                "simplified" => 1,
                _ => return None,
            };
            if place < by_position || taken[place] {
                return None;
            }
            taken[place] = true;
        }
    }
    if by_position > 2 {
        return None;
    }
    let named = arguments.iter().find_map(|argument| match argument {
        Expr::NamedArg(name, value) if name == "actual" => Some((**value).clone()),
        _ => None,
    });
    named.or_else(|| {
        arguments
            .iter()
            .find(|argument| !matches!(argument, Expr::NamedArg(..)))
            .cloned()
    })
}

/// Whether a matrix bracket holding a single array of three dimensions
/// or more is read as that array rather than as rows and columns.
///
/// Off by this switch the old reading stands, so that one binary gives
/// both numbers.
pub(crate) fn deep_matrix_open() -> bool {
    std::env::var_os("OXIDELICA_NO_DEEP_MATRIX").is_none()
}

/// Whether a member of one element of an array of components is read
/// with the shape the table measured for it. `OXIDELICA_NO_MEMBER_SHAPES`
/// closes the road, so that one binary gives both numbers.
fn member_shapes_open() -> bool {
    std::env::var_os("OXIDELICA_NO_MEMBER_SHAPES").is_none()
}

/// Whether a subscript after a member of an array of components goes
/// to the member. `OXIDELICA_OUTER_MEMBER_SUBSCRIPTS` restores the old
/// reading, which put it on the components, so that one binary gives
/// both numbers.
fn member_subscripts_open() -> bool {
    std::env::var_os("OXIDELICA_OUTER_MEMBER_SUBSCRIPTS").is_none()
}

/// Whether a member read off every element of a slice of components
/// takes the shape the table measured for it on each element.
/// `OXIDELICA_NO_SLICE_MEMBER_SHAPES` closes the road, so that one
/// binary gives both numbers.
fn slice_member_shapes_open() -> bool {
    std::env::var_os("OXIDELICA_NO_SLICE_MEMBER_SHAPES").is_none()
}

/// Every name in an array of names, in order.
fn visit_names(value: &Value, f: &mut dyn FnMut(&str)) {
    match value {
        Value::Scalar(Expr::Ref(name)) => f(name),
        Value::Scalar(_) => {}
        Value::Array(items) => items.iter().for_each(|item| visit_names(item, f)),
    }
}

/// Replace the names in an array of names by what `f` makes of each,
/// where it makes anything of it. `None` where it made nothing of any:
/// the caller's own reading then stands untouched.
fn try_map_names(
    value: &Value,
    f: &dyn Fn(&str) -> Option<Result<Value, String>>,
) -> Result<Option<Value>, String> {
    match value {
        Value::Scalar(Expr::Ref(name)) => f(name).transpose(),
        Value::Scalar(_) => Ok(None),
        Value::Array(items) => {
            let mut any = false;
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match try_map_names(item, f)? {
                    Some(mapped) => {
                        any = true;
                        out.push(mapped);
                    }
                    None => out.push(item.clone()),
                }
            }
            Ok(any.then_some(Value::Array(out)))
        }
    }
}

/// One part of a `[ ]` as the matrix it stands for: a scalar is one by
/// one, a vector of n is n rows of one, a matrix is itself.
pub(super) fn as_block(value: Value) -> Result<Vec<Vec<Expr>>, String> {
    Ok(match value {
        Value::Scalar(expr) => vec![vec![expr]],
        Value::Array(items) => {
            let mut rows = Vec::new();
            for item in items {
                match item {
                    Value::Scalar(expr) => rows.push(vec![expr]),
                    Value::Array(cells) => {
                        let mut line = Vec::new();
                        for cell in cells {
                            line.push(cell.scalar()?);
                        }
                        rows.push(line);
                    }
                }
            }
            rows
        }
    })
}

/// Read subscripts into an array value.
///
/// A subscript picks one element; a range, a `:` or a vector of indices
/// takes several. What matters is that the subscripts after a slice
/// apply *inside* each element it kept, not to the slice as a whole:
/// `a[:, 3]` is the third of every row, and reading the two in turn
/// would take the third row instead. `end` stands for the length of
/// the dimension it is written in.
fn index_into(
    value: Value,
    subscripts: &[Expr],
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Value, String> {
    if depth > MAX_DEPTH {
        return Err(format!("subscripts {NO_BOTTOM}"));
    }
    let Some((subscript, rest)) = subscripts.split_first() else {
        return Ok(value);
    };
    let Value::Array(items) = value else {
        return Err("more subscripts than dimensions".to_string());
    };
    let length = items.len();
    let constant_here = |e: &Expr| -> Option<f64> { settled_by(e, shapes) };
    let inner = |item: Value| index_into(item, rest, shapes, registry, scope, imports, depth + 1);
    let one = |index: f64| -> Result<Value, String> {
        if index.fract() != 0.0 || index < 1.0 || index as usize > length {
            return Err(format!("subscript {index} is outside an array of {length}"));
        }
        inner(items[index as usize - 1].clone())
    };
    let with_end = substitute_end(subscript, length as f64);
    if let Expr::ColonSubscript = &with_end {
        return Ok(Value::Array(
            items
                .into_iter()
                .map(inner)
                .collect::<Result<Vec<_>, String>>()?,
        ));
    }
    match expand(&with_end, shapes, registry, scope, imports, depth + 1)? {
        Value::Scalar(index) => {
            let Some(value) = constant_here(&index) else {
                // A subscript that is not settled until the run - the
                // logic tables read `NotTable[x]` off a signal - picks
                // its element by asking. Every element is a candidate,
                // and what comes out is the one whose place the index
                // names: a chain of `if index == k then a[k]`. Every
                // place is asked, the last one included, so an index
                // outside the array falls through to a value that is
                // no number rather than quietly taking the end.
                let mut candidates = Vec::with_capacity(items.len());
                for item in items {
                    candidates.push(inner(item)?);
                }
                // What is picked may itself be an array - a row of a
                // constant table, `fire[ka + 1, :]` of the space vector
                // modulation - and then the asking is done once for each
                // element, all of the candidates being of one shape. Two
                // shapes are not a choice the run can make, so they are
                // refused as before.
                let shape = candidates.first().map(Value::shape).unwrap_or_default();
                if !shape.is_empty()
                    && std::env::var_os("OXIDELICA_NO_RUNTIME_ROW").is_none()
                    && candidates
                        .iter()
                        .all(|candidate| candidate.shape() == shape)
                {
                    let flat: Vec<Vec<Expr>> = candidates
                        .iter()
                        .map(|candidate| {
                            let mut out = Vec::new();
                            candidate.flatten_into(&mut out);
                            out
                        })
                        .collect();
                    let boolean = is_boolean(&with_end);
                    let elements: Vec<Expr> = (0..flat[0].len())
                        .map(|at| {
                            let mut chosen = Expr::Number(f64::NAN);
                            for (place, candidate) in flat.iter().enumerate().rev() {
                                let names = match boolean {
                                    true => Expr::Bool(place != 0),
                                    false => Expr::Number(place as f64 + 1.0),
                                };
                                chosen = Expr::If(
                                    std::sync::Arc::new(Expr::Rel(
                                        crate::ast::RelOp::Eq,
                                        std::sync::Arc::new(index.clone()),
                                        std::sync::Arc::new(names),
                                    )),
                                    std::sync::Arc::new(candidate[at].clone()),
                                    std::sync::Arc::new(chosen),
                                );
                            }
                            chosen
                        })
                        .collect();
                    return Ok(reshape_value(elements, &shape));
                }
                let mut picked = Vec::with_capacity(candidates.len());
                for candidate in candidates {
                    picked.push(candidate.scalar()?);
                }
                let mut chosen = Expr::Number(f64::NAN);
                for (place, candidate) in picked.into_iter().enumerate().rev() {
                    // A Boolean index names its place by being `false`
                    // or `true` rather than by counting: comparing one
                    // against a number is comparing two different
                    // kinds, which the checker refuses outright.
                    let names = match is_boolean(&with_end) {
                        true => Expr::Bool(place != 0),
                        false => Expr::Number(place as f64 + 1.0),
                    };
                    chosen = Expr::If(
                        std::sync::Arc::new(Expr::Rel(
                            crate::ast::RelOp::Eq,
                            std::sync::Arc::new(index.clone()),
                            std::sync::Arc::new(names),
                        )),
                        std::sync::Arc::new(candidate),
                        std::sync::Arc::new(chosen),
                    );
                }
                return Ok(Value::Scalar(chosen));
            };
            // A Boolean subscript indexes off its `false` lower bound:
            // `false` is the first element, `true` the second.
            let value = if is_boolean(&with_end) {
                value + 1.0
            } else {
                value
            };
            one(value)
        }
        Value::Array(picks) => {
            // A vector subscript takes the elements it names, and what
            // follows applies inside each of them.
            let mut out = Vec::with_capacity(picks.len());
            for pick in picks {
                let pick = pick.scalar()?;
                let index = constant_here(&pick).ok_or_else(|| {
                    format!(
                        "a slicing subscript must be constant at compile time, \
                         and `{}` is not",
                        sketch(&pick)
                    )
                })?;
                out.push(one(index)?);
            }
            Ok(Value::Array(out))
        }
    }
}

/// A call left standing for the run to walk, as the value that stands
/// in for it.
///
/// The walk answers with numbers, and how many is what the function
/// declares: one for a scalar, as many as the length for an array, as
/// many as the members for a record. The model takes them one at a
/// time, by the subscript Modelica would write. A shape said wrongly
/// here is a shape said wrongly everywhere below, so a length that
/// cannot be seen answers as the one number a walk always gives.
fn standing_call(
    call: Expr,
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    imports: &[(String, String)],
) -> Result<Value, String> {
    let inherited = inlining::function_components(registry, class, 0);
    let answer = inherited.iter().find(|c| c.causality == Causality::Output);
    // A length taken from an input and not readable where the call
    // stands is refused, naming the output: answered as one number the
    // walk's first element would land on every name the model has.
    let sized_by_input = answer.is_some_and(|answer| {
        size_of_input_open()
            && matches!(answer.dimensions.as_slice(), [Expr::Call(size, _)] if size == "size")
    });
    let length = answer.and_then(|answer| match answer.dimensions.as_slice() {
        [Expr::Number(length)] => Some(*length as i64),
        // A length written as a name rather than a digit is a length
        // all the same: a random generator declares `output Integer
        // state[nState]` against the `constant Integer nState = 2` of
        // the package it sits in. Read as a shape that cannot be seen,
        // the call answered as one number where the model asked for
        // two, and `state[1:2] := initialState(...)` was refused for
        // being given one value for a run of two elements. The
        // constant belongs to the function's own scope, so it is
        // looked up there and nowhere else - a length guessed from a
        // name the function does not own would be a shape said
        // wrongly, which is a shape said wrongly everywhere below.
        // `Y[size(X, 1)]`: as long as what the call hands to `X`. The
        // walk lays the answer out by the length of the list it was
        // given, so the model has to take the same number of elements;
        // answering as one number put the first element on every name.
        [Expr::Call(size, of)] if size == "size" && size_of_input_open() => {
            length_handed_in(&call, of, &inherited)
                .or_else(|| constants::declared_length(&answer.dimensions[0], class, registry))
        }
        [only] if !matches!(only, Expr::Number(_)) => {
            constants::declared_length(only, class, registry)
        }
        // A record answers with its members, in the order it declared
        // them: the walk is handed it written that way.
        [] => lookup(registry, &answer.type_name, &class.name, imports)
            .filter(|of| of.kind == ClassKind::Record)
            .map(|of| record_fields_of(registry, of, 0).len() as i64)
            .filter(|members| *members > 0),
        _ => None,
    });
    // A record with an array among its fields is answered by the walk
    // as its numbers end to end, the array element by element - eight
    // for a gas mixture's `{p, T, X[6]}` - and taken here as three
    // places it put `X` on the third number alone and the walk's
    // fourth number nowhere: the call that handed that state on asked
    // for `state[4]`, which nothing answered (`FlueGasSixComponents`).
    // Such a record stands as its fields with the array nested, the
    // way a record handed whole is written out, each number at the
    // place the walk lays it. `OXIDELICA_NO_NESTED_RECORD_ANSWERS`
    // counts one place per field, as before.
    if let Some(nested) = answer
        .filter(|answer| answer.dimensions.is_empty())
        .filter(|_| std::env::var_os("OXIDELICA_NO_NESTED_RECORD_ANSWERS").is_none())
        .and_then(|answer| lookup(registry, &answer.type_name, &class.name, imports))
        .filter(|of| of.kind == ClassKind::Record)
        .and_then(|of| nested_record_answer(&call, of, class, registry))
    {
        return Ok(nested);
    }
    Ok(match length {
        None if sized_by_input => {
            return Err(format!(
                "`{}` is walked by the run and answers with `{}`, whose length is the size \
                 of an input the call does not hand in as a list",
                class.name,
                answer.map_or("", |answer| answer.name.as_str())
            ))
        }
        None => Value::Scalar(call),
        Some(length) => Value::Array(
            (1..=length)
                .map(|index| {
                    Value::Scalar(Expr::Index(
                        std::sync::Arc::new(call.clone()),
                        vec![Expr::Number(index as f64)],
                    ))
                })
                .collect(),
        ),
    })
}

/// The places of a walked record answer, one per number the walk lays
/// out - an array field element by element, text left out - in the
/// order of [`super::record_fields::handed_record_fields`]. `None`
/// where no field is an array, which is the old one-place-per-field
/// reading and stays it, or where a length cannot be seen from the
/// function's own scope: a guessed length would put every number after
/// it in the wrong seat. A body that takes the record reads it field by
/// field and regroups the places (`bind_record_argument`).
fn nested_record_answer(
    call: &Expr,
    of: &ClassDef,
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
) -> Option<Value> {
    let fields = super::record_fields::record_components(registry, of, 0);
    if fields.iter().all(|field| field.dimensions.is_empty()) {
        return None;
    }
    let laid = super::record_fields::handed_record_fields_in(
        registry,
        of,
        Some((&class.name, &class.imports)),
    );
    if laid.is_empty() {
        return None;
    }
    Some(Value::Array(
        (1..=laid.len())
            .map(|at| {
                Value::Scalar(Expr::Index(
                    std::sync::Arc::new(call.clone()),
                    vec![Expr::Number(at as f64)],
                ))
            })
            .collect(),
    ))
}

/// Whether an output written `Y[size(X, 1)]` is walked and taken at the
/// length handed to `X`. `OXIDELICA_NO_SIZE_OF_INPUT` keeps the old
/// refusal, so that one binary gives both numbers.
pub(super) fn size_of_input_open() -> bool {
    std::env::var_os("OXIDELICA_NO_SIZE_OF_INPUT").is_none()
}

/// The length of the list a call hands to the input `size(of[0], 1)`
/// names, where the call writes its arguments in order and that one is
/// a list. `None` for anything else, which leaves the length unseen.
fn length_handed_in(call: &Expr, of: &[Expr], components: &[Component]) -> Option<i64> {
    let (Expr::Call(_, args), [Expr::Ref(input), Expr::Number(axis)]) = (call, of) else {
        return None;
    };
    if *axis != 1.0 || args.iter().any(|arg| matches!(arg, Expr::NamedArg(..))) {
        return None;
    }
    let at = components
        .iter()
        .filter(|c| c.causality == Causality::Input)
        .position(|c| &c.name == input)?;
    match args.get(at)? {
        Expr::Array(items) => Some(items.len() as i64),
        _ => None,
    }
}

/// Whether `ndims(A)` (10.3.1) is left as it stands, as it was:
/// `OXIDELICA_NDIMS_UNREAD=1`.
fn ndims_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_NDIMS_UNREAD").is_some())
}

/// The array built-ins, and the ordinary ones applied to every element.
pub(super) fn expand_call(
    name: &str,
    args: &[Expr],
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Value, String> {
    let recur = |e: &Expr| expand(e, shapes, registry, scope, imports, depth + 1);
    let constant = |e: &Expr| -> Result<i64, String> {
        let value = recur(e)?.scalar()?;
        let value = settled_by(&value, shapes).ok_or_else(|| {
            format!(
                "`{name}` needs a length the compiler can see: {}",
                crate::flatten::names::sketch(&value)
            )
        })?;
        if value.fract() != 0.0 || value < 0.0 {
            return Err(format!(
                "`{name}`: a length must be a whole number, got {value}"
            ));
        }
        Ok(value as i64)
    };

    // `pure(f(x))` says where the call may stand and nothing of its value.
    if let ("pure", [called]) = (name, args) {
        return expand(called, shapes, registry, scope, imports, depth);
    }
    // A name an import gives is that import's, whatever built-in shares
    // it: `import Modelica.ComplexMath.sum` is how a battery's impedance
    // adds its phasors, and the arms below took the bare `sum` for the
    // reduction of numbers. Handed a list of records, that reduction
    // flattened every field into one total, the real and the imaginary
    // parts added together, and the equation came out between a
    // phasor and one number. Only a function with a body of its own
    // is followed: one declared `external "builtin"` is the built-in
    // under another name, and the arms below are what it means.
    if let Some(imported) = imported_function(name, registry, scope, imports) {
        return expand_call(&imported, args, shapes, registry, scope, imports, depth);
    }
    // One declared in a class around is nearer than any built-in as well.
    if let Some(own) = function_in_view(name, registry, scope, imports) {
        return expand_call(&own, args, shapes, registry, scope, imports, depth);
    }
    // And the other way round: `.sum` is the compiler's own `sum`, its
    // path resolved away, and it is how `ComplexMath.sum` writes the
    // reduction inside the very function that took the name. Matched
    // against the arms with its dot on, it met none of them and was
    // spread over its argument as if it were any scalar function.
    // Only where no class at the top answers to the name, so a user's
    // own top-level `.f` stays theirs, and only for the reductions this
    // layer works out whole: any other built-in keeps its dot, which is
    // how the passes after this one tell it from a namesake.
    let name = match name.strip_prefix('.') {
        Some(bare @ ("sum" | "product" | "min" | "max" | "vector" | "matrix" | "scalar"))
            if args.len() == 1 && !imported_builtins_kept() && registry.get(bare).is_none() =>
        {
            bare
        }
        _ => name,
    };
    // `S.f` in a class of a package whose `S` was replaced.
    let replaced = super::components::class_asked_under(registry, name, scope);
    let name = replaced.as_deref().unwrap_or(name);

    match (name, args.len()) {
        // A body written here in Rust takes what it was handed as it
        // was handed it - an array stays an array, so the run knows
        // how many numbers went into which argument - and answers with
        // one flat list, which a subscript takes a place of. Nothing
        // spreads over the elements: the body was written for the
        // whole.
        // A call the run walks is the same case: what it was handed
        // travels whole, and the answer is one flat list a subscript
        // takes a place of.
        (_, _)
            if crate::outside::written_here(name)
                || super::names::stands_for_the_run_here(name, scope) =>
        {
            let handed = args
                .iter()
                .map(|arg| Ok(recur(arg)?.into_expr()))
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::Scalar(Expr::Call(name.to_string(), handed)))
        }
        // `String(a, ...)` on a record is what the record's `'String'`
        // operator makes of it; on a number it stays for the string
        // pass to fold.
        ("String", _) if !args.is_empty() => {
            if let Some(record) = record_class_of(&args[0], shapes, registry, scope, imports) {
                if operator_function(registry, &record, "String", args.len()).is_some() {
                    return apply_operator(
                        &record, "String", args, shapes, registry, scope, imports, depth,
                    );
                }
            }
            let folded = args
                .iter()
                .map(|a| Ok(recur(a)?.into_expr()))
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::Scalar(Expr::Call(name.to_string(), folded)))
        }
        // How many dimensions it has, nought for a scalar (10.3.1), where
        // nobody in view has a function of that name.
        ("ndims", 1) if !ndims_unread() && lookup(registry, "ndims", scope, imports).is_none() => {
            let shape = recur(&args[0])?.shape();
            Ok(Value::Scalar(Expr::Number(shape.len() as f64)))
        }
        // How long an array is, which is a compile-time number.
        ("size", 1) => {
            fields_are_not_a_length(&args[0], shapes)?;
            let shape = recur(&args[0])?.shape();
            Ok(Value::Array(
                shape
                    .into_iter()
                    .map(|length| Value::Scalar(Expr::Number(length as f64)))
                    .collect(),
            ))
        }
        ("size", 2) => {
            fields_are_not_a_length(&args[0], shapes)?;
            let shape = recur(&args[0])?.shape();
            let dimension = constant(&args[1])?;
            // A table block declares `table` empty and fills it from a
            // file: asked how wide it is before the run, the shape of
            // the declaration says nothing, and the file says
            // everything. The same reading the sizes were measured by.
            // The declaration of a table on a file is `fill(0.0, 0,
            // 2)`: it has both dimensions, and the first of them is a
            // zero that says nothing about the numbers waiting in the
            // file. So the file answers wherever it can, not only
            // where the declaration is short of a dimension.
            let empty_here = shape
                .get((dimension - 1).max(0) as usize)
                .is_none_or(|length| *length == 0);
            if empty_here {
                let in_view = super::statements::texts_in_view();
                let text_of = |wanted: &str| in_view.get(wanted).cloned();
                let truth_of = |wanted: &str| shapes.consts.get(wanted).map(|value| *value != 0.0);
                let asks_a_table = matches!(&args[0], Expr::Ref(name)
                    if name == "table" || name.ends_with(".table"));
                if asks_a_table && truth_of("tableOnFile") == Some(true) {
                    if let (Some(file), Some(named)) = (text_of("fileName"), text_of("tableName")) {
                        let csv = super::table_files::Csv::asked(
                            text_of("delimiter"),
                            shapes.consts.get("nHeaderLines").copied(),
                        );
                        let read = csv
                            .map(|csv| super::table_files::table_in_file_as(&file, &named, &csv));
                        if let Some(Ok(rows)) = read {
                            let length = match dimension {
                                1 => Some(rows.len()),
                                2 => rows.first().map(|row| row.len()),
                                _ => None,
                            };
                            if let Some(length) = length {
                                return Ok(Value::Scalar(Expr::Number(length as f64)));
                            }
                        }
                    }
                }
            }
            // An empty array has no first element to read the rest of
            // its shape from: `fill(0.0, 0, 2)` expands to a list of no
            // rows, and its width of two lives only in the table of
            // measured sizes, where the declaration put it. Not for a
            // table on a file, though: there the declaration is only a
            // placeholder, the file is the width, and a file that did
            // not answer above leaves the width unknown.
            let on_file = shapes
                .consts
                .get("tableOnFile")
                .is_some_and(|value| *value != 0.0);
            let declared = match &args[0] {
                Expr::Ref(name)
                    if shape.first() == Some(&0)
                        && !on_file
                        && !super::table_files::old_file_tables() =>
                {
                    shapes
                        .sizes
                        .get(name.as_str())
                        .filter(|sizes| sizes.first() == Some(&0))
                        .and_then(|sizes| sizes.get((dimension - 1).max(0) as usize))
                        .map(|length| *length as usize)
                }
                _ => None,
            };
            // A `fill`, `zeros` or `ones` written in place says its
            // lengths outright, the empty ones included: `fill(0.0, 0,
            // 0)` expands to no rows, and its width lives only in the
            // call. Read from the call, not guessed from the expansion.
            let stated = (dimension >= 1)
                .then(|| super::constants::array_length(&args[0], (dimension - 1) as usize))
                .flatten()
                .map(|length| length as usize);
            let length = shape
                .get((dimension - 1).max(0) as usize)
                .or(declared.as_ref())
                .or(stated.as_ref())
                .ok_or_else(|| {
                    if std::env::var("OXSZ").is_ok() {
                        let mut named: Vec<&String> = shapes.sizes.keys().collect();
                        named.sort();
                        eprintln!(
                            "SZ {:?} scope={scope} known={:?}\n{}",
                            args[0],
                            &named[..named.len().min(12)],
                            std::backtrace::Backtrace::force_capture()
                        );
                    }
                    format!(
                        "size(..., {dimension}): {} is of shape {shape:?}",
                        crate::flatten::names::sketch(&args[0])
                    )
                })?;
            Ok(Value::Scalar(Expr::Number(*length as f64)))
        }
        // Reductions.
        // Summing an array of records adds them with the record's own
        // `'+'`, starting from its `'0'` - which is what that operator
        // is for. Without a `'0'` the first element starts it off, and
        // an empty array has nothing to start from at all.
        // `sum`, `product`, `min`, `max` and `vector`: one value
        // read off a whole array.
        ("sum" | "product" | "min" | "max" | "vector" | "matrix", 1) => {
            folded_over_an_array(name, &args[0], shapes, registry, scope, imports, depth)
        }
        // `scalar(A)` is the one element of an array whose every
        // dimension is one long, and a number of what is one already.
        // `scalar(size(breaks))` is how the media write the length of
        // a grid. Anything longer is refused by name rather than read
        // as its first element.
        ("scalar", 1) if std::env::var_os("OXIDELICA_NO_SCALAR_FOLD").is_none() => {
            let value = expand(&args[0], shapes, registry, scope, imports, depth + 1)?;
            let shape = value.shape();
            let mut items = Vec::new();
            value.flatten_into(&mut items);
            match <[Expr; 1]>::try_from(items) {
                Ok([one]) if shape.iter().all(|length| *length == 1) => Ok(Value::Scalar(one)),
                _ => Err(format!(
                    "`scalar` reads an array whose every dimension is one long, \
                     and this is of shape {shape:?}"
                )),
            }
        }
        ("zeros", _) | ("ones", _) if !args.is_empty() => {
            let value = if name == "ones" { 1.0 } else { 0.0 };
            let lengths = args
                .iter()
                .map(&constant)
                .collect::<Result<Vec<_>, String>>()?;
            Ok(nested(&lengths, &Expr::Number(value)))
        }
        // `fill(v, n, m, ...)` - the value, then the dimensions.
        ("fill", _) if args.len() > 2 => {
            let filler = recur(&args[0])?;
            let lengths = args[1..]
                .iter()
                .map(&constant)
                .collect::<Result<Vec<_>, String>>()?;
            Ok(nested_value(&lengths, &filler))
        }
        ("fill", 2) => {
            let filler = recur(&args[0])?;
            let length = constant(&args[1])?;
            Ok(nested_value(&[length], &filler))
        }
        // How many rows and columns a matrix on a file has, and the
        // matrix itself. Written in C in the standard library, and
        // this compiler opens those files already - it is what every
        // table block reads its numbers from.
        (
            "ModelicaIO_readMatrixSizes"
            | "ModelicaIO_readRealMatrix"
            | "Modelica.Utilities.Streams.readMatrixSize"
            | "Modelica.Utilities.Streams.readRealMatrix",
            _,
        ) => {
            let in_view = super::statements::texts_in_view();
            let text_of = |at: usize| match args.get(at) {
                Some(Expr::Str(held)) => Some(held.clone()),
                Some(Expr::Ref(name)) => in_view.get(name).cloned(),
                _ => None,
            };
            let (Some(file), Some(named)) = (text_of(0), text_of(1)) else {
                return Err(format!(
                    "`{name}` needs to know the file and the matrix by name before the run"
                ));
            };
            let rows = super::table_files::table_in_file(&file, &named)?;
            let width = rows.first().map_or(0, |row| row.len());
            match name.ends_with("Sizes") || name.ends_with("readMatrixSize") {
                true => Ok(Value::Array(vec![
                    Value::Scalar(Expr::Number(rows.len() as f64)),
                    Value::Scalar(Expr::Number(width as f64)),
                ])),
                false => Ok(Value::Array(
                    rows.iter()
                        .map(|row| {
                            Value::Array(
                                row.iter()
                                    .map(|held| Value::Scalar(Expr::Number(*held)))
                                    .collect(),
                            )
                        })
                        .collect(),
                )),
            }
        }
        // The array constructors and rearrangers: a shape built or a
        // shape turned about.
        (
            "transpose" | "identity" | "diagonal" | "cross" | "outerProduct" | "symmetric" | "skew"
            | "cat" | "linspace",
            _,
        ) => shaped_by_a_builtin(name, args, shapes, registry, scope, imports, depth),
        (PARTIAL_CALL, _) => Err(format!(
            "a function is given as an argument with some of what it takes already filled \
             in - {} - and there is nothing here to pass a function around in",
            args.first()
                .map_or(PARTIAL_CALL.to_string(), crate::flatten::names::sketch)
        )),
        _ if name.starts_with("Connections.") => {
            // `Connections.rooted(frame_a.R)` asks the connection graph
            // about a node, and the node is the name itself rather than
            // the values under it. The question is answered once the
            // graph is drawn, so the call stands as it was written.
            Ok(Value::Scalar(Expr::Call(name.to_string(), args.to_vec())))
        }
        _ => {
            // `Complex(1, 2)` builds a record. A declared
            // `'constructor'` is called if the record has one; failing
            // that, the fields are taken in the order they were
            // declared.
            if let Some(class) = lookup(registry, name, scope, imports) {
                if class.kind == ClassKind::Record
                    && operator_function(registry, &class.name, "constructor", args.len()).is_some()
                {
                    return apply_operator(
                        &class.name.clone(),
                        "constructor",
                        args,
                        shapes,
                        registry,
                        scope,
                        imports,
                        depth,
                    );
                }
                // A handle to something outside Modelica is built,
                // not called: what it is handed says what it stands
                // for, and nothing spreads over an array of it.
                if descends_from_external_object(registry, class, 0) {
                    return Ok(Value::Scalar(Expr::Call(
                        class.name.clone(),
                        handle_arguments(class, args, registry, scope, imports)?
                            .iter()
                            .map(|arg| Ok(recur(arg)?.into_expr()))
                            .collect::<Result<Vec<_>, String>>()?,
                    )));
                }
                if class.kind == ClassKind::Record {
                    // A record a class keeps a place for is built as
                    // the one the class asked under redeclared: a
                    // medium's `ThermodynamicState` has the fields
                    // that medium uses, and the base's has none at
                    // all. Where nothing was asked under, or the two
                    // are the same, this is the record it was.
                    let class = super::inlining::record_asked_under(class, registry);
                    // Given in order rather than by name, a record is
                    // built from exactly its fields.
                    let named = args.iter().any(|a| matches!(a, Expr::NamedArg(..)));
                    let fields = record_fields_of(registry, class, 0);
                    // `M350_50A()` gives nothing and means every field
                    // as the record declares it, which is exactly what
                    // writing the record out already does for a field
                    // a call left out. Counted against the field list
                    // it is a call short of its arity, and the refusal
                    // that raised was swallowed further out: the value
                    // was dropped and the declared type's own defaults
                    // stood in its place. For a material record that
                    // is the base's placeholder permeability of one
                    // where the sheet states twelve hundred - a wrong
                    // number given quietly, which is the worst thing
                    // this compiler can do.
                    if let (false, Some(by_name)) = (named, first_fields(registry, class, args)) {
                        return record_written_out(class, &by_name, registry, &recur);
                    }
                    if !named && !args.is_empty() && fields.len() != args.len() {
                        return Err(format!(
                            "`{}` is built from {} field(s), {} given",
                            class.name,
                            fields.len(),
                            args.len()
                        ));
                    }
                    return record_written_out(class, args, registry, &recur);
                }
            }
            if let Some(handed) = named_functions_handed(name, args, registry, scope, imports, &[])
            {
                return expand_call(name, &handed, shapes, registry, scope, imports, depth);
            }
            // One given by the name of its input goes to its place first.
            let handed_by_name = args.iter().any(|arg| {
                matches!(arg, Expr::NamedArg(_, value)
                    if matches!(&**value, Expr::Call(head, _) if head == PARTIAL_CALL))
            });
            if handed_by_name && !bare_functions_refused() {
                let in_order = lookup(registry, name, scope, imports)
                    .and_then(|class| named_in_order(class, registry, args));
                if let Some(in_order) = in_order {
                    return expand_call(name, &in_order, shapes, registry, scope, imports, depth);
                }
            }
            // A function handed over as an argument, with some of its
            // inputs already filled in. There is nowhere to put a
            // function value and nowhere it would survive to - the
            // walk takes numbers - so the receiving function is
            // specialized instead: a copy of it with the function
            // input replaced by ordinary numeric ones, and every call
            // to that input rewritten into a direct call of the
            // target. The language allows a function value in exactly
            // one place, an argument, so every giver and taker is
            // visible right here.
            if args
                .iter()
                .any(|arg| matches!(arg, Expr::Call(head, _) if head == PARTIAL_CALL))
            {
                if let Some(class) = lookup(registry, name, scope, imports) {
                    if class.kind == ClassKind::Function {
                        let own = receiver_under_its_package(name, class, registry, scope, imports);
                        let class = own.as_ref().unwrap_or(class);
                        let (copy, rest) = specialized(class, args, registry, scope, imports)?;
                        let copy_name = copy.name.clone();
                        super::statements::remember_specialization(copy);
                        return expand_call(
                            &copy_name, &rest, shapes, registry, scope, imports, depth,
                        );
                    }
                }
            }
            // A user function that takes or returns an array is inlined
            // with the arrays intact - vectorizing it element by element
            // would compute something else entirely.
            if let Some(class) = lookup(registry, name, scope, imports) {
                if class.kind == ClassKind::Function && takes_or_gives_an_array(class, registry) {
                    // Arguments given by name that fill the inputs in
                    // order are the same call given in order, and in
                    // order is the road the rest of this branch reads.
                    // A record handed by name otherwise went through
                    // as its fields each wearing the name, and matched
                    // to the inputs by place rather than by name.
                    if let Some(in_order) = named_in_order(class, registry, args) {
                        return expand_call(
                            name, &in_order, shapes, registry, scope, imports, depth,
                        );
                    }
                    let values = args
                        .iter()
                        .map(&recur)
                        .collect::<Result<Vec<_>, String>>()?;
                    let values = records_matched_by_name(
                        class, args, values, shapes, registry, scope, imports,
                    );
                    // A function written for one record handed a whole
                    // array of them is called once per element, which
                    // is the vectorization the language gives every
                    // function. It has to be seen before the body is
                    // written out, because the body reads the fields by
                    // name and there is no name for the fields of three
                    // records at once.
                    // A function whose inputs are all single numbers is
                    // inlined here only because it answers with a
                    // record, and handed arrays it is the plain
                    // vectorization after all: `fromPolar` over three
                    // amplitudes and three angles is three phasors. Run
                    // whole, the record's fields flattened into the row
                    // and the equation came out between a three-by-two
                    // and a two.
                    if let Some(spread) = spread_of_scalar_inputs(class, registry, &values) {
                        let elements = (0..spread)
                            .map(|index| {
                                let args = values
                                    .iter()
                                    .map(|value| match value {
                                        Value::Array(items) => items[index].clone().scalar(),
                                        Value::Scalar(expr) => Ok(expr.clone()),
                                    })
                                    .collect::<Result<Vec<_>, String>>()?;
                                expand(
                                    &Expr::Call(name.to_string(), args),
                                    shapes,
                                    registry,
                                    scope,
                                    imports,
                                    depth + 1,
                                )
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        return Ok(Value::Array(elements));
                    }
                    if let Some(spread) = spread_of_records(class, registry, shapes, &values) {
                        let elements = (0..spread.times)
                            .map(|index| {
                                let args =
                                    one_of_each(&values, &spread, index, shapes, registry, &recur)?;
                                expand(
                                    &Expr::Call(name.to_string(), args),
                                    shapes,
                                    registry,
                                    scope,
                                    imports,
                                    depth + 1,
                                )
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        return Ok(Value::Array(elements));
                    }
                    // The shape each argument turned out to have is
                    // what a `[:]` input takes its length from.
                    let mut argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
                    // An empty array has no first element to read the
                    // rest of its shape from, so `fill(0, 0, 0)` came
                    // out as `[0]` and a matrix arrived as a vector.
                    // The lengths it was written with, or declared
                    // with, still say every axis.
                    for (shape, arg) in argument_shapes.iter_mut().zip(args) {
                        if shape.as_slice() == [0] {
                            if let Some(whole) = empty_shape_stated(arg, shapes) {
                                *shape = whole;
                            }
                        }
                    }
                    let arguments: Vec<Expr> =
                        values.into_iter().map(|value| value.into_expr()).collect();
                    let arguments =
                        records_kept_whole(class, registry, arguments, &mut argument_shapes);
                    // Worked out under the name the call wrote: a
                    // media function called as `Medium.density` has
                    // to find the medium's own records, not the ones
                    // of the base that wrote it.
                    // The name as the call wrote it, and where the
                    // site could resolve its head: `Medium.density`
                    // is written against a package the model named,
                    // and the body has never heard that name.
                    // Worked out under the name the call wrote, with
                    // the head of that name put through the same
                    // lookup as any class: `Medium.density` names a
                    // package the model called `Medium`, and the body
                    // has never heard that name. A call written with
                    // no path at all - one body calling another of
                    // the same base - keeps whatever scope it was
                    // already being worked out under, which is how a
                    // medium's own functions are reached from a body
                    // of the base.
                    // Only where the body might want it: a function
                    // that takes a record of a kind its own class
                    // leaves for another to fill is the one this is
                    // for, and asking for anything else is work for
                    // nothing. The head of the name is put through
                    // the same lookup as any class, since a call may
                    // be written against a package the model named.
                    // The head of the name put through the same
                    // lookup as any class, since a call may be
                    // written against a package the model named:
                    // `Medium.density` where `Medium` is whatever
                    // this model said it was.
                    // Only where the class was reached through a name
                    // of its own rather than by its full path: a
                    // media function is called as `Medium.density`,
                    // where `Medium` is whatever this model said it
                    // was, and that is the one case the body's own
                    // names may mean something else. A call written
                    // by the path the class actually has says nothing
                    // new, and nothing is asked about it.
                    let _asked = name.rsplit_once('.').and_then(|(head, _)| {
                        (!super::inlining::AskedAs::head_is_own_path(&class.name, head)).then(
                            || {
                                let package = lookup(registry, head, scope, imports)?;
                                inlining::AskedAs::through(head, package, registry, scope, imports)
                            },
                        )?
                    });
                    // The function the call really means: the medium
                    // this was asked under may have redeclared it
                    // with inputs its base never had.
                    // And a call with no name of its own for the package
                    // it was written in, to a function that package only
                    // inherits: see `AskedAs::inherited_into`.
                    // A name brought in by an `import` or a short class
                    // may lead through a package of its own.
                    let _named =
                        inlining::AskedAs::by_another_name(name, class, registry, scope, imports);
                    let _inherited = inlining::AskedAs::inherited_into(class, scope, registry);
                    let class = inlining::function_asked_under(class, registry);
                    let result = inlining::inline_function(
                        class,
                        &arguments,
                        &argument_shapes,
                        shapes.consts,
                        registry,
                        depth + 1,
                    )?;
                    // A call that could not be inlined comes back as
                    // itself. Expanding it again would ask the same
                    // question and get the same answer, for ever; and
                    // there is nothing else to do with it here, since
                    // what stands in for an un-inlined call is a walk,
                    // and a walk carries numbers rather than arrays.
                    // A call that could not be inlined comes back as
                    // itself, and the run walks it. The walk takes
                    // arrays and answers with one number, so a call
                    // standing here is a number - and one that would
                    // answer otherwise is refused where the body is
                    // gathered, by name.
                    if matches!(&result, Expr::Call(called, _) if inlining::stands_for(called, class))
                    {
                        // A call left standing is walked, and a walk
                        // may answer with several numbers. The model
                        // takes them one at a time, by the subscript
                        // Modelica would write.
                        // A `redeclare function extends density`
                        // writes a body and nothing else: what it
                        // answers with is its base's declaration, not
                        // its own. Reading the components it wrote
                        // found none, and a function with no output
                        // was taken for one answering with a record of
                        // as many members as the input had - so a
                        // density came back as a state of two.
                        return standing_call(result, class, registry, imports);
                    }
                    // What the inlining built has to be read once more,
                    // since a body written in arrays answers with one.
                    // That reading is a walk of whatever was built, and
                    // what a steam table builds is enormous: the water
                    // properties fold a property of a property of a
                    // state, and the tree runs past the depth this
                    // compiler follows.
                    //
                    // Failing there was fatal, and it need not be. A
                    // call that could not be built at all is left
                    // standing for the run to walk, and one that was
                    // built but cannot be carried means the same
                    // thing: the run will walk it. So the refusal is
                    // caught and answered the way the other is, which
                    // also spares the reading that was going to fail.
                    let carried = expand(&result, shapes, registry, scope, imports, depth + 1);
                    return match carried {
                        Err(why) if why.contains(crate::flatten::algorithms::NO_BOTTOM) => {
                            // Left standing the same way, shape and
                            // all: a body answering with several
                            // numbers is taken one at a time, and
                            // saying it is a scalar would be a shape
                            // that lies.
                            //
                            // And under the flat model's name, the
                            // way every other call left standing is:
                            // under the copy carried for the medium
                            // it was asked under, where the medium
                            // changes what the body reads. Named by
                            // the class that wrote it, the velocity
                            // of sound of `ReferenceAir.Air_dT` was
                            // walked as `Air_Base`'s and stopped on
                            // `dT_explicit`, a constant only the
                            // medium gives.
                            let standing = if standing_writer_on() {
                                Expr::Call(class.name.clone(), arguments)
                            } else {
                                inlining::left_standing(class, &arguments, registry)?
                            };
                            standing_call(standing, class, registry, imports)
                        }
                        answered => answered,
                    };
                }
            }
            // Anything else: an ordinary call, applied to every element
            // when an argument turns out to be an array.
            let values = args
                .iter()
                .map(&recur)
                .collect::<Result<Vec<_>, String>>()?;
            let arrayed = values.iter().any(|value| matches!(value, Value::Array(_)));
            // A specialized copy is not in the registry, so the lookup
            // above never finds it and it arrives here as if it were an
            // ordinary scalar function. It is not: Brent's method made
            // for `T_phX` takes the mass fractions as `Real[:] X`, and
            // spread over a vector of one it answered a temperature as
            // a vector of one - a density `p/(R*T)` then had an array
            // for a divisor, and a temperature an equation between
            // shapes `[]` and `[1]`. An array landing on an input that
            // is itself an array goes in whole, and the walk takes it
            // whole, the way it takes any call it is left to answer.
            // A copy carried under its medium is not in the registry
            // either, and is the same case: the body behind the pair
            // takes its lists whole. Read as an ordinary call it was
            // spread over the mass fractions, and `setState_psX` of the
            // flue gas came back as three states where the model wanted
            // one - the model that no longer flattened once the callees
            // of a copy became copies of their own.
            if arrayed && !whole_into_copies_off() {
                if let Some(body) = super::carried::carried_pair(name)
                    .and_then(|(body, _)| registry.get(body.as_str()).copied())
                {
                    let handed: Vec<Expr> = values.into_iter().map(Value::into_expr).collect();
                    let call = Expr::Call(name.to_string(), handed);
                    return standing_call(call, body, registry, imports);
                }
                if let Some(copy) = super::statements::specialization(name) {
                    let inputs: Vec<Component> = inlining::function_components(registry, &copy, 0)
                        .into_iter()
                        .filter(|held| held.causality == Causality::Input)
                        .collect();
                    let lands_on_an_array = inputs.iter().zip(&values).any(|(input, value)| {
                        matches!(value, Value::Array(_)) && !input.dimensions.is_empty()
                    });
                    if lands_on_an_array {
                        let handed: Vec<Expr> = values.into_iter().map(Value::into_expr).collect();
                        let call = Expr::Call(name.to_string(), handed);
                        return standing_call(call, &copy, registry, imports);
                    }
                }
            }
            if !arrayed {
                let scalars = values
                    .into_iter()
                    .map(Value::scalar)
                    .collect::<Result<Vec<_>, String>>()?;
                // `homotopy(actual, simplified)` means its `actual`
                // argument outside the homotopy method of
                // initialization, which this compiler does not run. Left
                // a call, the whole of it went to the scalar resolver,
                // where a refusal met in `actual` came back as a bare
                // `?` from a top-level equation even though the same
                // refusal, met inside a function body, was caught and
                // handled (`TestWallFriction`). Taking `actual` here -
                // by name when it is named, the first positional
                // argument otherwise - keeps the only part that carries
                // meaning, as the scalar path would have read it. OXIDELICA_NO_HOMOTOPY_CATCH puts
                // the old path back, for pairs and bisections.
                if name == "homotopy" && std::env::var_os("OXIDELICA_NO_HOMOTOPY_CATCH").is_none() {
                    if let Some(actual) = homotopy_actual(&scalars) {
                        return Ok(Value::Scalar(actual));
                    }
                }
                return resolve(
                    &Expr::Call(name.to_string(), scalars),
                    shapes.loop_vars,
                    shapes.consts,
                    shapes.sizes,
                    registry,
                    scope,
                    imports,
                    depth + 1,
                )
                .map(Value::Scalar);
            }
            // The call spreads over the elements, a scalar argument
            // travelling unchanged to every one - the vectorization the
            // language gives every scalar function.
            let length = values
                .iter()
                .filter_map(|value| match value {
                    Value::Array(items) => Some(items.len()),
                    Value::Scalar(_) => None,
                })
                .max()
                .expect("at least one argument is an array");
            if values
                .iter()
                .any(|value| matches!(value, Value::Array(items) if items.len() != length))
            {
                return Err(format!(
                    "`{name}`: its array arguments must have one length"
                ));
            }
            let elements = (0..length)
                .map(|index| {
                    // A row of a matrix is itself an array, and the call
                    // spreads over it the same way: `pre(mem)` of the
                    // digital memories is a matrix of `pre`s, and asking
                    // each row to be one scalar refused it.
                    let nested = values.iter().any(|value| {
                        matches!(value, Value::Array(items) if matches!(items[index], Value::Array(_)))
                    });
                    if nested && std::env::var_os("OXIDELICA_NO_RUN_TIME_PLACE").is_none() {
                        let args = values
                            .iter()
                            .map(|value| match value {
                                Value::Array(items) => items[index].clone().into_expr(),
                                Value::Scalar(expr) => expr.clone(),
                            })
                            .collect::<Vec<_>>();
                        return expand(
                            &Expr::Call(name.to_string(), args),
                            shapes,
                            registry,
                            scope,
                            imports,
                            depth + 1,
                        );
                    }
                    let args = values
                        .iter()
                        .map(|value| match value {
                            Value::Array(items) => items[index].clone().scalar(),
                            Value::Scalar(expr) => Ok(expr.clone()),
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    // Through `resolve`, so a user function still
                    // inlines per element instead of surviving as a call.
                    let call = Expr::Call(name.to_string(), args);
                    let element = resolve(
                        &call,
                        shapes.loop_vars,
                        shapes.consts,
                        shapes.sizes,
                        registry,
                        scope,
                        imports,
                        depth + 1,
                    )?;
                    // A scalar function answering with a record answers
                    // with a record per element: `fromPolar` over three
                    // amplitudes and three angles is three phasors, not
                    // one array of six numbers. Read as a scalar the two
                    // fields flattened into the row and the equation was
                    // between a three-by-two and a two.
                    match &element {
                        Expr::Array(_) => {
                            expand(&element, shapes, registry, scope, imports, depth + 1)
                        }
                        _ => Ok(Value::Scalar(element)),
                    }
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(Value::Array(elements))
        }
    }
}

/// Combine two values with an arithmetic operator.
///
/// Written with a dot the operator always works element by element.
/// Written plainly, `+` and `-` do too, while `*` between two vectors is
/// their scalar product and `/` only divides by a scalar - which is what
/// the language means by them.
pub(super) fn combine(
    op: BinOp,
    left: &Value,
    right: &Value,
    elementwise: bool,
) -> Result<Value, String> {
    let apply = |a: &Expr, b: &Expr| {
        Expr::Bin(
            op,
            std::sync::Arc::new(a.clone()),
            std::sync::Arc::new(b.clone()),
        )
    };
    if elementwise || matches!(op, BinOp::Add | BinOp::Sub) {
        return zip_values(left, right, &apply);
    }
    match (op, left, right) {
        (BinOp::Mul, Value::Array(a), Value::Array(b)) => {
            let (left_shape, right_shape) = (left.shape(), right.shape());
            match (left_shape.len(), right_shape.len()) {
                // Vector times vector is their scalar product.
                (1, 1) => {
                    if a.len() != b.len() {
                        let (mut left_items, mut right_items) = (Vec::new(), Vec::new());
                        left.flatten_into(&mut left_items);
                        right.flatten_into(&mut right_items);
                        return Err(format!(
                            "a scalar product needs equal lengths, got {} and {}: \
                             {:?} against {:?}",
                            a.len(),
                            b.len(),
                            left_items.first(),
                            right_items.first()
                        ));
                    }
                    let products = zip_values(left, right, &apply)?;
                    let mut terms = Vec::new();
                    products.flatten_into(&mut terms);
                    Ok(Value::Scalar(sum_of(terms)))
                }
                // Matrix times vector, vector times matrix, and matrix
                // times matrix follow the usual row-by-column rule.
                (2, 1) => a
                    .iter()
                    .map(|row| combine(BinOp::Mul, row, right, false))
                    .collect::<Result<Vec<_>, String>>()
                    .map(Value::Array),
                (1, 2) => {
                    let columns = right_shape[1];
                    (0..columns)
                        .map(|column| {
                            let column = pick_column(b, column)?;
                            combine(BinOp::Mul, left, &column, false)
                        })
                        .collect::<Result<Vec<_>, String>>()
                        .map(Value::Array)
                }
                (2, 2) => a
                    .iter()
                    .map(|row| combine(BinOp::Mul, row, right, false))
                    .collect::<Result<Vec<_>, String>>()
                    .map(Value::Array),
                _ => Err("`*` between arrays deeper than matrices".to_string()),
            }
        }
        (BinOp::Div, _, Value::Array(_)) => {
            let (mut left_items, mut right_items) = (Vec::new(), Vec::new());
            left.flatten_into(&mut left_items);
            right.flatten_into(&mut right_items);
            Err(format!(
                "an array cannot be a divisor; use `./` for element by element: \
                 `{:?}` over `{:?}` of shape `{:?}`",
                left_items.first(),
                right_items.first(),
                right.shape()
            ))
        }
        _ => zip_values(left, right, &apply),
    }
}

/// How many factors an entry of a matrix power may be written with. A 2
/// by 2 matrix is written out to its thirteenth power and refused at the
/// fourteenth.
const MAX_POWER_TERMS: f64 = 65_536.0;

/// A square matrix to a whole power, which 10.6.8 defines by repeated
/// multiplication: `a^0` is the identity and `a^3` is `a*a*a`. The
/// power of each element on its own is written `.^`.
fn matrix_power(base: &Value, exponent: Option<f64>) -> Result<Value, String> {
    let shape = base.shape();
    if shape.len() != 2 || shape[0] != shape[1] {
        return Err(format!(
            "`^` takes a square matrix, and this is of shape {shape:?}; \
             use `.^` for element by element"
        ));
    }
    let Some(exponent) = exponent.filter(|n| *n >= 0.0 && n.fract() == 0.0) else {
        return Err(
            "a matrix is raised only to a whole power of zero or more, known before the run"
                .to_string(),
        );
    };
    // Each entry of the answer is a sum written out in full, and every
    // multiplication makes it `shape[0]` times longer.
    let terms = (shape[0] as f64).powf(exponent - 1.0) * exponent;
    if terms > MAX_POWER_TERMS {
        return Err(format!(
            "a matrix of shape {shape:?} to the power {exponent} writes {terms:e} factors \
             into each entry, and the most written out here is {MAX_POWER_TERMS}"
        ));
    }
    if exponent == 0.0 {
        let row = |i: usize| {
            let entry = |j: usize| Value::Scalar(Expr::Number(f64::from(u8::from(i == j))));
            Value::Array((0..shape[0]).map(entry).collect())
        };
        return Ok(Value::Array((0..shape[0]).map(row).collect()));
    }
    let mut power = base.clone();
    for _ in 1..exponent as usize {
        power = combine(BinOp::Mul, &power, base, false)?;
    }
    Ok(power)
}

/// Whether a default of a record's field is read by the names of whoever
/// builds the record: `OXIDELICA_RECORD_DEFAULTS_OUTSIDE=1`, the old
/// reading.
pub(super) fn defaults_read_outside() -> bool {
    static OUTSIDE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OUTSIDE.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_DEFAULTS_OUTSIDE").is_some())
}

/// The default of a field as the record means it.
///
/// `record F Real x; Real w = 2*x; end F;` says `w` is twice the `x` of
/// the record. Written out as it stands, `F(x = 6)` read the `x` of the
/// model that built it, without a word where the model had one.
pub(super) fn in_the_records_terms(
    value: &Expr,
    class: &ClassDef,
    held: &[Component],
    registry: &HashMap<&str, &ClassDef>,
    settled: &HashMap<String, Expr>,
) -> Expr {
    let members: Vec<&str> = held.iter().map(|member| member.name.as_str()).collect();
    let of_the_class = |value: &Expr| {
        let value =
            super::components::resolve_call_names(value, registry, &class.name, &class.imports);
        super::constants::substitute_class_constants(
            &value,
            registry,
            &class.name,
            &class.imports,
            &members,
        )
    };
    let value = of_the_class(value);
    // A default may be written on a member declared after it.
    let mut known = settled.clone();
    for _ in 0..held.len() {
        let mut moved = false;
        for member in held {
            let Some(own) = member.binding.as_ref() else {
                continue;
            };
            if known.contains_key(&member.name) {
                continue;
            }
            let own = of_the_class(own);
            if members
                .iter()
                .all(|name| known.contains_key(*name) || !names_a_member(&own, name))
            {
                known.insert(member.name.clone(), of_the_members(&own, &known));
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    // A member nobody gives a value to is named with its record, so that
    // no namesake outside is read in its place.
    for member in &members {
        known
            .entry(member.to_string())
            .or_insert_with(|| Expr::Ref(format!("{}.{member}", class.name)));
    }
    of_the_members(&value, &known)
}

/// Whether an expression names a member, whole or a part of it.
pub(super) fn names_a_member(expr: &Expr, member: &str) -> bool {
    if let Expr::Ref(name) = expr {
        return name.split(['.', '[']).next() == Some(member);
    }
    let mut found = false;
    let _ = expr.map_children(&mut |child| {
        found |= names_a_member(child, member);
        child.clone()
    });
    found
}

/// The members an expression names put as what they are worth.
fn of_the_members(expr: &Expr, known: &HashMap<String, Expr>) -> Expr {
    match expr {
        Expr::Ref(name) => {
            let (head, rest) = match name.split_once('.') {
                Some((head, rest)) => (head, Some(rest)),
                None => (name.as_str(), None),
            };
            let Some(worth) = known.get(head) else {
                return expr.clone();
            };
            match (rest, worth) {
                (None, _) => worth.clone(),
                (Some(rest), Expr::Ref(whole)) => Expr::Ref(format!("{whole}.{rest}")),
                (Some(rest), _) => rest.split('.').fold(worth.clone(), |of, part| {
                    Expr::Member(std::sync::Arc::new(of), part.to_string())
                }),
            }
        }
        // The name a comprehension counts by hides a member of that name.
        Expr::Comprehension(body, by, over) => {
            let mut inside = known.clone();
            inside.remove(by);
            Expr::Comprehension(
                std::sync::Arc::new(of_the_members(body, &inside)),
                by.clone(),
                std::sync::Arc::new(of_the_members(over, known)),
            )
        }
        _ => expr.map_children(&mut |child| of_the_members(child, known)),
    }
}

/// A record written out: `Complex(1, 2)`, `Orientation(T = ..., w =
/// ...)`.
///
/// A record instance already comes out of the array layer as its
/// members in the order they were declared, so one written out comes
/// out the same way and the equation between them lines up member by
/// member. Members may be given in order or by name, and one nobody
/// gave stands on the value its declaration gives it.
fn record_written_out(
    class: &ClassDef,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    recur: &dyn Fn(&Expr) -> Result<Value, String>,
) -> Result<Value, String> {
    // Every member the record has, its bases' among them and in their
    // order: `record S extends B; Real p; end S` is `B`'s fields and
    // then `p`, which is the order everything else reads a record in.
    //
    // Reading only what the record wrote itself built a value shorter
    // than the record - the water states are four fields over a fifth
    // inherited from the two-phase medium - and the caller measuring
    // the same record honestly then said it wanted five and got four.
    // A constant of a record is not one of its members: the battery
    // parameter records inherit a `constant String CellType` that says
    // what kind of cell they describe, and it belongs to the class
    // rather than to any value of it. Counted among the members, one
    // record written out came to five things where the declaration
    // held four.
    let held: Vec<Component> = record_fields::record_components(registry, class, 0)
        .into_iter()
        .filter(|member| member.variability != Variability::Constant)
        .collect();
    let mut members = Vec::new();
    let mut position = 0;
    // What the members settled so far are worth, for a default written
    // on one of them. Those given are known before any default is read.
    let mut settled: HashMap<String, Expr> = args
        .iter()
        .filter_map(|arg| match arg {
            Expr::NamedArg(name, value) => Some((name.clone(), (**value).clone())),
            _ => None,
        })
        .collect();
    // A name that is nobody's member is a value going nowhere: the
    // states were built with `phase = 1` and the `phase` was dropped
    // without a word, which is a guess dressed as an answer.
    for arg in args {
        if let Expr::NamedArg(name, _) = arg {
            if !held.iter().any(|member| &member.name == name) {
                return Err(format!(
                    "`{}` written out is given `{name}`, and the record has no such member{}",
                    class.name,
                    statements::where_the_names_landed()
                ));
            }
        }
    }
    for member in &held {
        let given = args.iter().find_map(|arg| match arg {
            Expr::NamedArg(name, value) if name == &member.name => Some((**value).clone()),
            _ => None,
        });
        let given = given.or_else(|| {
            let taken = args
                .get(position)
                .filter(|arg| !matches!(arg, Expr::NamedArg(..)))
                .cloned();
            if taken.is_some() {
                position += 1;
            }
            taken
        });
        let declared = || {
            let value = member.binding.as_ref()?;
            Some(match defaults_read_outside() {
                true => value.clone(),
                false => in_the_records_terms(value, class, &held, registry, &settled),
            })
        };
        let given = given.or_else(declared);
        if let Some(value) = &given {
            settled.insert(member.name.clone(), value.clone());
        }
        let value = given.ok_or_else(|| {
            format!(
                "`{}` written out says nothing about its member `{}`, and the declaration \
                 gives it no value either",
                class.name, member.name
            )
        })?;
        members.push(recur(&value)?);
    }
    Ok(Value::Array(members))
}

/// Whether any argument or answer of a function is more than one value.
///
/// The dimensions may be written on the declaration - `input Real
/// u[3]` - or come with its type, as they do for `input Orientation T`
/// where `type Orientation = Real[3, 3]`. A record counts too: it
/// comes out of this layer as its members, which is more than one
/// value however each of them is shaped. All of them mean the same
/// thing here - the function is inlined with what it deals in intact,
/// rather than applied to one element at a time.
/// What a handle was handed, in the order its constructor declares.
///
/// A handle is built the way a function is called: by position, by
/// name, or not at all where the declaration gives a value of its own.
/// The standard library's gears build a table handle entirely by name,
/// and what is behind the handle can only be read once the names are
/// back in their places.
fn handle_arguments(
    class: &ClassDef,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Result<Vec<Expr>, String> {
    let made = lookup(
        registry,
        &format!("{}.constructor", class.name),
        scope,
        imports,
    );
    let inputs: Vec<Component> = made
        .map(|made| {
            inlining::function_components(registry, made, 0)
                .into_iter()
                .filter(|c| c.causality == Causality::Input)
                .collect()
        })
        .unwrap_or_default();
    // No constructor to read the order from: the arguments stand as
    // they were written, which is what a handle built by position
    // comes to anyway.
    if inputs.is_empty() {
        return Ok(args.to_vec());
    }
    let mut placed: Vec<Option<Expr>> = vec![None; inputs.len()];
    let mut position = 0;
    for arg in args {
        match arg {
            Expr::NamedArg(name, value) => {
                let at = inputs
                    .iter()
                    .position(|input| &input.name == name)
                    .ok_or_else(|| {
                        format!("`{}` is built with no argument named `{name}`", class.name)
                    })?;
                placed[at] = Some((**value).clone());
            }
            one => {
                if position < placed.len() {
                    placed[position] = Some(one.clone());
                }
                position += 1;
            }
        }
    }
    let made = made.expect("inputs came from a constructor");
    Ok(inputs
        .iter()
        .zip(placed)
        .map(|(input, given)| match given {
            Some(given) => given,
            // What the constructor's own declaration gives, where the
            // call left it out. A name it holds is the constructor's,
            // so it is read there.
            None => input.binding.as_ref().map_or(Expr::Number(0.0), |value| {
                substitute_class_constants(value, registry, &made.name, &made.imports, &[])
            }),
        })
        .collect())
}

/// How a call spreads: how many times it is made, and which of its
/// arguments are taken apart, one element to each call.
///
/// The count alone does not say which. A record travels written as an
/// array of its fields, so `Complex(2, 0)` beside a `Complex v[2]` is
/// an array of two beside an array of two, and told apart by length it
/// was dealt out a field to each call: `2*v` ended in `(0, 0)` where
/// `(4, 0)` was owed. Whoever found the array of records knows which
/// argument it was, so the answer carries it.
pub(super) struct Spread {
    pub(super) times: usize,
    pub(super) taken_apart: Vec<bool>,
}

/// Whether what spreads is told by length alone, as it was before:
/// `OXIDELICA_NO_SPREAD_MASK`, so that one binary gives both halves of
/// a measurement.
fn spread_by_length() -> bool {
    std::env::var_os("OXIDELICA_NO_SPREAD_MASK").is_some()
}

/// One round of a spreading call: the arguments with each spreading
/// array taken down to its `index`th record, written out as fields,
/// and everything else travelling unchanged.
pub(super) fn one_of_each(
    values: &[Value],
    spread: &Spread,
    index: usize,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    recur: &impl Fn(&Expr) -> Result<Value, String>,
) -> Result<Vec<Expr>, String> {
    values
        .iter()
        .zip(&spread.taken_apart)
        .map(|(value, taken_apart)| match value {
            Value::Array(items) if *taken_apart => {
                let one = items[index].clone();
                match written_out(&one, shapes, registry, recur)? {
                    Some(fields) => Ok(fields.into_expr()),
                    None => Ok(one.into_expr()),
                }
            }
            other => Ok(other.clone().into_expr()),
        })
        .collect()
}

/// The class of the record a value stands for, where it stands for a
/// whole one rather than a field of one.
///
/// One element of an array of records is named rather than written
/// out: `v[1]` where `v` is `Complex[3]`. What says it is a record is
/// the array it is an element of.
fn whole_record<'a>(
    value: &Value,
    shapes: &Shapes,
    registry: &HashMap<&str, &'a ClassDef>,
) -> Option<&'a ClassDef> {
    let Value::Scalar(Expr::Ref(path)) = value else {
        return None;
    };
    // A subscript is what says this is one of an array rather than the
    // array itself: `v` of a record type has already been written out
    // as its fields by the time anything looks here.
    if !path.contains('[') {
        return None;
    }
    // A declaration is written once however many of it there are, so
    // the table is keyed without the subscripts of what is asked for -
    // but the path an instance sits at may carry subscripts of its
    // own, and those are part of the key. So the subscripts come off
    // from the right, and the first name the table knows is the one.
    let mut shortened = path.to_string();
    // The path as written is asked first. An instance below an array
    // sits at a path the table filed with the subscripts on it -
    // `mediums[1].state` is a record the walk filed under that very
    // name - and shortening before asking throws the answer away.
    if let Some(of) = shapes.records.get(&shortened) {
        return registry.get(of.as_str()).copied();
    }
    while let Some(open) = shortened.rfind('[') {
        let close = shortened[open..].find(']')?;
        shortened = format!("{}{}", &shortened[..open], &shortened[open + close + 1..]);
        if let Some(of) = shapes.records.get(&shortened) {
            return registry.get(of.as_str()).copied();
        }
    }
    None
}

/// Every record an array names written out as its fields.
///
/// One element of an array of records is a name - `v[1]` of a
/// `Complex[3]` - and a name is not something an equation can stand
/// between: what the model holds is `v[1].re` and `v[1].im`. So an
/// equation side is written out before the two are put together, and
/// an array of records and an array of their fields become the same
/// thing.
pub(super) fn records_written_out(
    value: Value,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    recur: &impl Fn(&Expr) -> Result<Value, String>,
) -> Result<Value, String> {
    Ok(match value {
        Value::Scalar(_) => match written_out(&value, shapes, registry, recur)? {
            Some(fields) => fields,
            None => value,
        },
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| records_written_out(item, shapes, registry, recur))
                .collect::<Result<Vec<_>, String>>()?,
        ),
    })
}

/// A value that names a whole record, written out as its fields in the
/// order the record declared them, each worked out where it stands.
/// `None` where the value does not name one.
pub(super) fn written_out(
    value: &Value,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    recur: &impl Fn(&Expr) -> Result<Value, String>,
) -> Result<Option<Value>, String> {
    let Some(of) = whole_record(value, shapes, registry) else {
        return Ok(None);
    };
    let Value::Scalar(Expr::Ref(path)) = value else {
        return Ok(None);
    };
    Ok(Some(Value::Array(
        record_fields_of(registry, of, 0)
            .into_iter()
            .map(|field| recur(&Expr::Ref(format!("{path}.{field}"))))
            .collect::<Result<Vec<_>, String>>()?,
    )))
}

/// How many times a call spreads, where an input written for one
/// record was handed an array of them.
///
/// A record arrives written as an array of its fields, so one
/// `Complex` and three of them are both arrays. What tells them apart
/// is depth: the fields of one record are values, and three records
/// are three arrays. Nothing spreads unless an input asked for a
/// record and got that, and every spreading argument has to spread the
/// same number of times.
pub(super) fn spread_of_records(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    shapes: &Shapes,
    values: &[Value],
) -> Option<Spread> {
    let inputs: Vec<Component> = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    let by_length = spread_by_length();
    let mut spread = None;
    for (input, value) in inputs.iter().zip(values) {
        if !input.dimensions.is_empty()
            || record_fields::record_input_fields(registry, class, input).is_none()
        {
            continue;
        }
        let Value::Array(items) = value else { continue };
        // One record of an array is named rather than written out, so
        // an array of names is an array of records and an array of
        // values is the fields of one.
        let one_record = |item: &Value| {
            whole_record(item, shapes, registry).is_some()
                || written_out_record(item, shapes, registry, class, input)
        };
        // A matrix of records spreads over its rows, and each row over
        // its records in its turn. Only where every field of the record
        // is a single value: a record of two matrices is itself two
        // arrays of rows, and nothing in the shape tells them apart.
        let a_row = |item: &Value| {
            !by_length
                && matches!(item, Value::Array(row) if !row.is_empty() && row.iter().all(one_record))
                && record_fields::record_input_class(registry, class, input).is_some_and(|of| {
                    record_fields::record_components(registry, of, 0)
                        .iter()
                        .all(|field| field.dimensions.is_empty())
                })
        };
        if items.is_empty() || !(items.iter().all(one_record) || items.iter().all(a_row)) {
            continue;
        }
        if spread.is_some_and(|already| already != items.len()) {
            return None;
        }
        spread = Some(items.len());
    }
    let times = spread?;
    let taken_apart = values
        .iter()
        .enumerate()
        .map(|(at, value)| {
            matches!(value, Value::Array(items) if items.len() == times)
                && (by_length
                    || inputs
                        .get(at)
                        .is_none_or(|input| comes_apart(value, input, class, shapes, registry)))
        })
        .collect();
    Some(Spread { times, taken_apart })
}

/// Whether an operand is a matrix of records: an array that spreads
/// over the record its operator takes, whose elements spread again.
pub(super) fn rows_of_records(
    value: &Value,
    function: &ClassDef,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
) -> bool {
    let Value::Array(rows) = value else {
        return false;
    };
    !spread_by_length()
        && rows.iter().any(|row| {
            matches!(row, Value::Array(_))
                && spread_of_records(function, registry, shapes, std::slice::from_ref(row))
                    .is_some()
        })
}

/// Whether an array as long as the spread is one element for each call
/// rather than one value for all of them.
///
/// An input that takes a record was handed the fields of one where any
/// element is a plain value, and an input declared with dimensions was
/// handed its one value where the array has no more of them than that.
/// The rest is the array the call spreads over.
fn comes_apart(
    value: &Value,
    input: &Component,
    class: &ClassDef,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
) -> bool {
    if input.dimensions.is_empty()
        && record_fields::record_input_fields(registry, class, input).is_some()
    {
        let Value::Array(items) = value else {
            return false;
        };
        return !items.iter().any(|item| {
            matches!(item, Value::Scalar(_)) && whole_record(item, shapes, registry).is_none()
        });
    }
    // The type may be a short name for an array: `Vector` for `Real[3]`.
    let mut input = input.clone();
    resolve_type(registry, &mut input, &class.name, &class.imports);
    value.shape().len() > input.dimensions.len()
}

/// Whether a value is one record of an array already written out as
/// its fields.
///
/// The rule above reads an element of an array of records by its
/// name - `vs[1]` - which is how a variable of the model arrives.
/// A value that was computed rather than named has no name left:
/// `{conj(vs[k]) for k in 1:3}` is three records each of them already
/// its fields, and read by the name test alone the three were taken
/// for the fields of one and refused for being three where two were
/// wanted. What says a value is one record here is its depth and its
/// width: an array of exactly as many plain values as the input's
/// record declares fields.
///
/// Two names of whole records are two records and not one: a row of a
/// `Complex A[2, 2]` is `A[1, 1]` and `A[1, 2]`, as many plain names as
/// `Complex` has fields.
fn written_out_record(
    value: &Value,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    input: &Component,
) -> bool {
    let Some(fields) = record_fields::record_input_fields(registry, class, input) else {
        return false;
    };
    let Value::Array(items) = value else {
        return false;
    };
    items.len() == fields.len()
        && !items.is_empty()
        && items.iter().all(|item| matches!(item, Value::Scalar(_)))
        && (spread_by_length() || {
            let wanted = record_fields::record_input_class(registry, class, input);
            !items.iter().all(|item| {
                whole_record(item, shapes, registry)
                    .is_some_and(|of| wanted.is_some_and(|wanted| wanted.name == of.name))
            })
        })
}

/// How many elements a call spreads over where every input the
/// function declares is a single number and an argument is an array.
///
/// Such a function is inlined whole only because it answers with a
/// record - `fromPolar` gives a `Complex` - and handed arrays it wants
/// the vectorization every scalar function gets, one call per element.
/// Where any input is declared an array, or takes a record, nothing
/// spreads: the body was written for the whole thing.
fn spread_of_scalar_inputs(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    values: &[Value],
) -> Option<usize> {
    let inputs: Vec<Component> = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    let mut spread = None;
    for (input, value) in inputs.iter().zip(values) {
        let mut input = input.clone();
        resolve_type(registry, &mut input, &class.name, &class.imports);
        if !input.dimensions.is_empty()
            || record_fields::record_input_fields(registry, class, &input).is_some()
        {
            return None;
        }
        let Value::Array(items) = value else { continue };
        if spread.is_some_and(|already| already != items.len()) {
            return None;
        }
        spread = Some(items.len());
    }
    spread
}

/// Whether a subscripted base keeps a dimension: one subscript that is
/// a colon or a range, so what it reads is a list of elements rather
/// than one. Only the one-subscript case is read, since there each
/// element is one record and nothing else.
fn sliced(base: &Expr) -> bool {
    matches!(base, Expr::Index(_, subscripts)
        if subscripts.len() == 1
            && matches!(subscripts[0], Expr::ColonSubscript | Expr::Range(..)))
}

/// Whether a member of a slice of records is read by place, as it was
/// before: `OXIDELICA_SLICES_BY_PLACE`, so that one binary gives both
/// halves of a measurement.
fn slices_by_place() -> bool {
    std::env::var_os("OXIDELICA_SLICES_BY_PLACE").is_some()
}

/// One field of one record of a slice: a record named whole has the
/// field under its name, and a record worked out as its fields has it
/// at the place the record declares it. Anything else is refused by
/// name rather than guessed at.
fn field_of_one(item: &Value, fields: &[String], path: &str) -> Result<Value, String> {
    match item {
        Value::Scalar(Expr::Ref(name)) => Ok(Value::Scalar(Expr::Ref(format!("{name}.{path}")))),
        Value::Array(held) if held.len() == fields.len() => {
            match fields.iter().position(|field| field == path) {
                Some(place) => Ok(held[place].clone()),
                None => Err(format!("a record of the slice has no field `{path}`")),
            }
        }
        other => Err(format!(
            "`.{path}` of a slice of records, and one element is not a record: {}",
            names::sketch(&other.clone().into_expr())
        )),
    }
}

/// A record handed to an input of another record type, its fields put
/// in the order the input declares them.
///
/// A record arrives at a call written out as its fields, in the order
/// its own type declares them, and the body binds them to the input's
/// fields by place. Where the two types are one, the places agree.
/// Where they are two - which the language allows, a record being
/// compatible with any other whose fields have the same names - the
/// places do not: the bends of the standard library hand their
/// `Fittings` geometry, `d_hyd, R_0, delta, K`, to a `Dissipation`
/// input declared `d_hyd, delta, K, R_0`, and read by place the radius
/// of curvature became the angle of turning. The bend then gave a
/// pressure loss of 3.3e8 Pa for one kilogram a second through a pipe
/// of ten centimetres, and nothing refused it. Matched by name, as the
/// language says, each field goes where its name is.
///
/// Only where both are records, the value has one item per field of
/// the record handed over, and the names are the same set: anything
/// else is left as it came. `OXIDELICA_RECORDS_BY_PLACE` keeps the old
/// reading so that one binary gives both numbers.
fn records_matched_by_name(
    class: &ClassDef,
    args: &[Expr],
    values: Vec<Value>,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Vec<Value> {
    if std::env::var_os("OXIDELICA_RECORDS_BY_PLACE").is_some() {
        return values;
    }
    if args.iter().any(|arg| matches!(arg, Expr::NamedArg(..))) {
        return values;
    }
    let inputs: Vec<Component> = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let reordered = (|| {
                let input = inputs.get(index)?;
                if !input.dimensions.is_empty() {
                    return None;
                }
                let wanted = record_fields::record_input_class(registry, class, input)?;
                let given = record_class_of(args.get(index)?, shapes, registry, scope, imports)?;
                let given = registry.get(given.as_str())?;
                if given.name == wanted.name {
                    return None;
                }
                let Value::Array(items) = &value else {
                    return None;
                };
                let from = record_fields_of(registry, given, 0);
                let to = record_fields_of(registry, wanted, 0);
                if from == to || from.len() != items.len() || from.len() != to.len() {
                    return None;
                }
                let placed: Option<Vec<Value>> = to
                    .iter()
                    .map(|field| {
                        let at = from.iter().position(|f| f == field)?;
                        Some(items[at].clone())
                    })
                    .collect();
                placed.map(Value::Array)
            })();
            reordered.unwrap_or(value)
        })
        .collect()
}

/// The records of a list handed to an input that takes an array of
/// them, written back as records rather than as their fields.
///
/// `ComplexMath.sum({Complex(1, f), Complex(2, 5)})` works the list out
/// before the body is reached, and what arrives is a list of lists of
/// numbers: nothing in it says it was ever a list of phasors, so the
/// body's `v[:].re` could not tell a record from a row, and the class
/// was gone before any table could be asked. Written back as calls of
/// the record, the body's own reading finds the class again. Only
/// where a call with the fields in order means exactly those fields -
/// a record with no constructor of that many inputs, or one whose
/// inputs are the fields by name and in order - so that rebuilding the
/// record cannot build a different one.
fn records_kept_whole(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    arguments: Vec<Expr>,
    shapes: &mut [Vec<i64>],
) -> Vec<Expr> {
    if slices_by_place() {
        return arguments;
    }
    let inputs: Vec<Component> = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    let mut out = Vec::with_capacity(arguments.len());
    for (index, argument) in arguments.into_iter().enumerate() {
        let kept = (|| {
            if argument_is_named(&argument) {
                return None;
            }
            let input = inputs.get(index)?;
            if input.dimensions.len() != 1 {
                return None;
            }
            let record = record_fields::record_input_class(registry, class, input)?;
            let fields = record_fields_of(registry, record, 0);
            let Expr::Array(items) = &argument else {
                return None;
            };
            let all_written_out = !items.is_empty()
                && items.iter().all(|item| {
                    matches!(item, Expr::Array(held)
                        if held.len() == fields.len()
                            && held.iter().all(|one| !matches!(one, Expr::Array(_))))
                });
            if !all_written_out || !rebuilt_as_written(registry, record, &fields) {
                return None;
            }
            let rebuilt = items
                .iter()
                .map(|item| match item {
                    Expr::Array(held) => Expr::Call(record.name.clone(), held.clone()),
                    other => other.clone(),
                })
                .collect();
            Some(Expr::Array(rebuilt))
        })();
        match kept {
            Some(rebuilt) => {
                if let Some(shape) = shapes.get_mut(index) {
                    shape.truncate(1);
                }
                out.push(rebuilt);
            }
            None => out.push(argument),
        }
    }
    out
}

fn argument_is_named(argument: &Expr) -> bool {
    matches!(argument, Expr::NamedArg(..))
}

/// Whether calling a record with its fields in order builds exactly
/// those fields.
pub(super) fn rebuilt_as_written(
    registry: &HashMap<&str, &ClassDef>,
    record: &ClassDef,
    fields: &[String],
) -> bool {
    let Some(constructor) = operator_function(registry, &record.name, "constructor", fields.len())
    else {
        return true;
    };
    let takes: Vec<String> = inlining::function_components(registry, constructor, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .map(|c| c.name)
        .collect();
    takes.len() == fields.len() && takes.iter().zip(fields).all(|(a, b)| a == b)
}

/// The full name of the function a bare call names through an import,
/// where the import is of a function with a Modelica body. A dotted
/// name is already whole, and a name no import gives is left to the
/// built-ins and to lookup as before.
fn imported_function(
    name: &str,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    if name.contains('.') || imported_builtins_kept() {
        return None;
    }
    let (_, target) = imports.iter().find(|(local, _)| local == name)?;
    let class = lookup(registry, target, scope, imports)?;
    (class.kind == ClassKind::Function && class.external_call.is_none() && class.name != name).then(
        || {
            inlining::reached_through(name, class, registry, scope, imports)
                .unwrap_or_else(|| class.name.clone())
        },
    )
}

/// The full name of the function a bare call finds in the classes around
/// it, where the name is one of the array built-ins (5.3.1: the nearest
/// declaration is the one meant, and the predefined ones stand outside
/// all of them). `sum({1, 7})` beside a `function sum` answered with the
/// built-in total, without a word. One at the very top has no longer name
/// to be told by and is left. `OXIDELICA_OWN_BUILTINS_PASSED=1` passes
/// them by, as it was.
fn function_in_view(
    name: &str,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    static PASSED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let builtin = matches!(
        name,
        "sum"
            | "product"
            | "min"
            | "max"
            | "size"
            | "ndims"
            | "fill"
            | "zeros"
            | "ones"
            | "vector"
            | "matrix"
            | "scalar"
            | "transpose"
            | "identity"
            | "diagonal"
            | "linspace"
            | "cat"
            | "cross"
            | "skew"
            | "symmetric"
            | "outerProduct"
    );
    if !builtin
        || *PASSED.get_or_init(|| std::env::var_os("OXIDELICA_OWN_BUILTINS_PASSED").is_some())
    {
        return None;
    }
    let class = lookup(registry, name, scope, imports)?;
    (class.kind == ClassKind::Function && class.external_call.is_none() && class.name != name).then(
        || {
            inlining::reached_through(name, class, registry, scope, imports)
                .unwrap_or_else(|| class.name.clone())
        },
    )
}

/// Whether a bare call keeps the built-in of its name even where an
/// import gives the name to a function, as it did before:
/// `OXIDELICA_IMPORTED_BUILTINS_KEPT`, so that one binary gives both
/// halves of a measurement.
fn imported_builtins_kept() -> bool {
    std::env::var_os("OXIDELICA_IMPORTED_BUILTINS_KEPT").is_some()
}

fn takes_or_gives_an_array(class: &ClassDef, registry: &HashMap<&str, &ClassDef>) -> bool {
    // A `redeclare function extends density` writes a body and nothing
    // else: what it takes and answers with belongs to the function it
    // extends. Reading only what it wrote for itself found no
    // declarations at all, so a function taking a record was taken for
    // one taking nothing, and the call was spread over the record's
    // fields as if they were elements - a density of one number came
    // back shaped like the state of two it was asked about.
    inlining::function_components(registry, class, 0)
        .iter()
        .any(|component| {
            if component.causality == Causality::None {
                return false;
            }
            if lookup(registry, &component.type_name, &class.name, &class.imports)
                .is_some_and(|of| of.kind == ClassKind::Record)
            {
                return true;
            }
            let mut component = component.clone();
            resolve_type(registry, &mut component, &class.name, &class.imports);
            !component.dimensions.is_empty()
        })
}

/// A call whose named arguments fill the next inputs in declared
/// order, written with every argument in its place.
///
/// `eta(state = s)` and `eta(s)` are one call. Only a run with no gap
/// is rewritten: an input left out in the middle takes its default,
/// and writing the ones after it in place would hand the default's
/// place to somebody else. Nothing named, a name that is no input,
/// or a gap answers `None` and the call is read as it was written.
fn named_in_order(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    args: &[Expr],
) -> Option<Vec<Expr>> {
    if std::env::var_os("OXIDELICA_NO_NAMED_IN_ORDER").is_some() {
        return None;
    }
    let first_named = args
        .iter()
        .position(|arg| matches!(arg, Expr::NamedArg(..)))?;
    if args[first_named..]
        .iter()
        .any(|arg| !matches!(arg, Expr::NamedArg(..)))
    {
        return None;
    }
    let inputs: Vec<String> = inlining::function_components(registry, class, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .map(|c| c.name)
        .collect();
    let mut in_order = args[..first_named].to_vec();
    let mut left = args.len() - first_named;
    for input in inputs.iter().skip(first_named) {
        if left == 0 {
            break;
        }
        let given = args[first_named..].iter().find_map(|arg| match arg {
            Expr::NamedArg(named, value) if named == input => Some((**value).clone()),
            _ => None,
        })?;
        in_order.push(given);
        left -= 1;
    }
    (left == 0).then_some(in_order)
}

/// What an expression comes to, read against the parameters and the
/// loop variables in view.
///
/// Where there are no loop variables - which is nearly always - the
/// parameters are read as they stand. Copying them to add nothing to
/// them is what a model with a thousand of them cannot afford, and
/// this is asked once per subscript, length and condition.
pub(super) fn settled_by(expr: &Expr, shapes: &Shapes) -> Option<f64> {
    if shapes.loop_vars.is_empty() {
        return const_eval(expr, shapes.consts);
    }
    let mut env = shapes.consts.clone();
    env.extend(shapes.loop_vars.iter().map(|(k, v)| (k.clone(), *v)));
    const_eval(expr, &env)
}

/// One column of a matrix given by rows, as a vector value.
pub(super) fn pick_column(rows: &[Value], column: usize) -> Result<Value, String> {
    rows.iter()
        .map(|row| {
            let Value::Array(cells) = row else {
                return Err("a matrix row must be an array".to_string());
            };
            cells
                .get(column)
                .cloned()
                .ok_or_else(|| "the rows of a matrix must be equally wide".to_string())
        })
        .collect::<Result<Vec<_>, String>>()
        .map(Value::Array)
}

/// The sum of a list of expressions, or zero when it is empty.
pub(super) fn sum_of(terms: Vec<Expr>) -> Expr {
    terms
        .into_iter()
        .reduce(|a, b| Expr::Bin(BinOp::Add, std::sync::Arc::new(a), std::sync::Arc::new(b)))
        .unwrap_or(Expr::Number(0.0))
}

/// Apply a scalar operation to every element of a value.
pub(super) fn map_value(value: &Value, f: &dyn Fn(Expr) -> Expr) -> Value {
    match value {
        Value::Scalar(expr) => Value::Scalar(f(expr.clone())),
        Value::Array(items) => Value::Array(items.iter().map(|item| map_value(item, f)).collect()),
    }
}

/// Scalars in row-major order, put back into the shape they were taken
/// from - the inverse of `Value::flatten_into`.
fn reshape_value(elements: Vec<Expr>, shape: &[usize]) -> Value {
    let Some((&first, rest)) = shape.split_first() else {
        return Value::Scalar(
            elements
                .into_iter()
                .next()
                .unwrap_or(Expr::Number(f64::NAN)),
        );
    };
    let stride = rest.iter().product::<usize>().max(1);
    let mut elements = elements.into_iter();
    Value::Array(
        (0..first)
            .map(|_| reshape_value(elements.by_ref().take(stride).collect(), rest))
            .collect(),
    )
}

/// Pair two values element by element, broadcasting a scalar over an
/// array. Arrays of different shapes are an error, not a guess.
pub(super) fn zip_values(
    left: &Value,
    right: &Value,
    f: &dyn Fn(&Expr, &Expr) -> Expr,
) -> Result<Value, String> {
    Ok(match (left, right) {
        (Value::Scalar(a), Value::Scalar(b)) => Value::Scalar(f(a, b)),
        (Value::Array(items), Value::Scalar(b)) => Value::Array(
            items
                .iter()
                .map(|item| zip_values(item, &Value::Scalar(b.clone()), f))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        (Value::Scalar(a), Value::Array(items)) => Value::Array(
            items
                .iter()
                .map(|item| zip_values(&Value::Scalar(a.clone()), item, f))
                .collect::<Result<Vec<_>, String>>()?,
        ),
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                // What the two sides are, not only how long they are:
                // a length against a length names no variable and no
                // model, and this refusal is reached from a dozen
                // places. The first element of each is enough to say
                // which arrays these were.

                let side = |items: &[Value]| match items.first() {
                    Some(Value::Scalar(first)) => format!("{first:?}"),
                    Some(nested) => format!("{nested:?}"),
                    None => "an empty array".to_string(),
                };
                return Err(format!(
                    "arrays of {} and {} elements do not fit together: {} against {}",
                    a.len(),
                    b.len(),
                    side(a),
                    side(b)
                ));
            }
            Value::Array(
                a.iter()
                    .zip(b)
                    .map(|(x, y)| zip_values(x, y, f))
                    .collect::<Result<Vec<_>, String>>()?,
            )
        }
    })
}

/// The scalar references an array name stands for: `v` of `Real v[3]`
/// is `{v[1], v[2], v[3]}`.
pub(super) fn elements_of(name: &str, sizes: &[i64]) -> Value {
    match sizes.split_first() {
        None => Value::Scalar(Expr::Ref(name.to_string())),
        Some((&length, rest)) => Value::Array(
            (1..=length)
                .map(|index| {
                    if rest.is_empty() {
                        Value::Scalar(Expr::Ref(element_name(name, &[index])))
                    } else {
                        // Deeper dimensions keep the subscripts together,
                        // which is how the flat names are written.
                        let inner = elements_of(name, rest);
                        prefix_subscript(&inner, name, index)
                    }
                })
                .collect(),
        ),
    }
}

/// Split `plug.pin.v` into the array `plug.pin` and the member `v`,
/// where some prefix of the name is an array this table has measured.
/// The longest prefix wins: `a.b.c` with both `a` and `a.b` measured is
/// the member `c` of the array `a.b`.
pub(super) fn member_of_array<'a>(
    name: &'a str,
    sizes: &HashMap<String, Vec<i64>>,
) -> Option<(&'a str, &'a str)> {
    let mut cut = name.rfind('.')?;
    loop {
        let (array, member) = (&name[..cut], &name[cut + 1..]);
        if sizes.contains_key(array) {
            return Some((array, member));
        }
        cut = array.rfind('.')?;
    }
}

/// Put an outer subscript in front of the ones a nested value carries.
pub(super) fn prefix_subscript(value: &Value, name: &str, index: i64) -> Value {
    match value {
        Value::Scalar(Expr::Ref(inner)) => {
            let subscripts = inner
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix('['))
                .and_then(|rest| rest.strip_suffix(']'))
                .unwrap_or_default();
            Value::Scalar(Expr::Ref(format!("{name}[{index},{subscripts}]")))
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| prefix_subscript(item, name, index))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Emit one equation per element, refusing sides that do not match.
pub(super) fn push_equations(lhs: &Value, rhs: &Value, acc: &mut Flat) -> Result<(), String> {
    let (left_shape, right_shape) = (lhs.shape(), rhs.shape());
    if left_shape != right_shape {
        if std::env::var("OXI_PROBE").is_ok() {
            let mut l = Vec::new();
            let mut r = Vec::new();
            lhs.flatten_into(&mut l);
            rhs.flatten_into(&mut r);
            eprintln!(
                "probe pusheq {left_shape:?} = {right_shape:?} lhs0={:?} rhs_n={}",
                l.first()
                    .map(|e| format!("{e:?}").chars().take(45).collect::<String>()),
                r.len()
            );
        }
        let (mut left, mut right) = (Vec::new(), Vec::new());
        lhs.flatten_into(&mut left);
        rhs.flatten_into(&mut right);
        // Two sides that hold no values at all are the same equation
        // however their shapes are written. A medium with no mass
        // fractions gives every port `Xi_outflow[0]`, and the model
        // says `ports[i].Xi_outflow = medium.Xi` about it: an array of
        // nothing against a name that was never given a shape, and
        // A medium with no mass fractions gives every port
        // `Xi_outflow[0]`, and the model says `ports[i].Xi_outflow =
        // medium.Xi` about it: an array of nothing against a name that
        // never got a shape of its own. The two are written
        // differently and hold the same nothing between them, and
        // refusing them refused the whole of the Fluid library for
        // saying something empty twice.
        //
        // What settles it is how many values each side really holds
        // along the axes it shares. A shape with a nought in it holds
        // none whatever else it says, and a name with no shape stands
        // for one place that nothing fills. Where both come to nothing
        // there is no equation to write and nothing to refuse.
        // A shape with a nought in it holds nothing whatever else it
        // says; the side written as names got one place per name, and
        // those places are the same nothing. What has to agree is the
        // lengths they share - four ports each carrying nothing is
        // nothing, four against three is a model saying two different
        // things.
        let empty_shape = |shape: &[usize]| shape.contains(&0);
        // The dimensions before the empty one are what has to agree:
        // a run of two states each carrying nothing is `[1, 2]`
        // against `[1, 0]`, and comparing the last pair asks two to
        // equal nothing. What the library writes is `statesFM =
        // fill(Medium.setState_phX(...), 0)` where the medium has no
        // trace substances - the outer run is real, the inner is the
        // nothing both sides agree on.
        let outer_of = |shape: &[usize]| -> Vec<usize> {
            shape
                .iter()
                .take_while(|length| **length != 0)
                .copied()
                .collect()
        };
        let (left_outer, right_outer) = (outer_of(&left_shape), outer_of(&right_shape));
        let shared = left_outer.len().min(right_outer.len());
        let same_outer = left_outer[..shared] == right_outer[..shared];
        if (empty_shape(&left_shape) || empty_shape(&right_shape)) && same_outer {
            return Ok(());
        }
        return Err(format!(
            "an equation between shapes {left_shape:?} and {right_shape:?}: {} = {}",
            left.first().map_or("()".to_string(), |e| format!("{e:?}")),
            right.first().map_or("()".to_string(), |e| format!("{e:?}")),
        ));
    }
    let (mut left, mut right) = (Vec::new(), Vec::new());
    lhs.flatten_into(&mut left);
    rhs.flatten_into(&mut right);
    for (lhs, rhs) in left.into_iter().zip(right) {
        // A subscript the run settles reads its element by asking
        // which place the index names, and what that builds is a
        // choice among values. A choice can be read but not assigned:
        // standing on the left it names no variable, and the equation
        // it makes says nothing a solver can hold to. Refused here
        // rather than left to come out as a number no one asked for.
        if matches!(lhs, Expr::If(..)) {
            return Err(format!(
                "the left of an equation must name a variable, and a subscript \
                 the run settles gives a choice among them instead: {}",
                crate::flatten::names::sketch(&lhs)
            ));
        }
        let origin = acc.origin.clone();
        acc.equations.push(EquationItem { lhs, rhs, origin });
    }
    Ok(())
}

/// No record instances are in scope here.
pub(super) fn no_records() -> &'static HashMap<String, String> {
    static EMPTY: std::sync::OnceLock<HashMap<String, String>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(HashMap::new)
}

/// Whether a subscript list holds a range that picks nothing.
///
/// `1:0` is how the standard library writes "none of them" when a
/// count is zero, and a slice by it is the empty array whatever the
/// name it is written on holds.
fn empty_range_subscript(subscripts: &[Expr], shapes: &Shapes) -> bool {
    subscripts.iter().any(|subscript| {
        let Expr::Range(from, step, to) = subscript else {
            return false;
        };
        // A stepped range is left alone: the count is the same
        // arithmetic, but nothing in the library writes an empty one
        // with a step, and guessing wrong here would swallow a slice
        // that means something.
        if step.is_some() {
            return false;
        }
        let (Some(from), Some(to)) = (settled_by(from, shapes), settled_by(to, shapes)) else {
            return false;
        };
        to < from
    })
}

/// Whether a record handed over under its bare name is to be left
/// unread. `OXIDELICA_NO_BARE_RECORDS` is kept so that one binary can
/// be measured against itself over the whole library.
fn bare_records_off() -> bool {
    std::env::var_os("OXIDELICA_NO_BARE_RECORDS").is_some()
}

/// Whether a specialized copy is to be spread over an array handed to
/// an array input, as it was before. `OXIDELICA_SPREAD_COPIES` is kept
/// so that one binary can be measured against itself over the whole
/// library.
fn whole_into_copies_off() -> bool {
    std::env::var_os("OXIDELICA_SPREAD_COPIES").is_some()
}

/// The old road for a call whose inlined body was too deep to read
/// again: left standing under the name of the class that wrote it,
/// whatever medium it was asked under.
fn standing_writer_on() -> bool {
    std::env::var_os("OXIDELICA_STANDING_WRITER").is_some()
}

/// The fields of a record handed over to a specialized copy, each as
/// one number the copy can declare an input for.
///
/// A field with dimensions is one name per element - `alow[1]` and its
/// six neighbours - because the copy takes numbers and a list bound to
/// one name is a list where a number was wanted. The NASA gas record
/// is nine tenths arrays, so a splitting that could only do scalars
/// gave up on every ideal gas in the library.
fn handed_record_fields(
    registry: &HashMap<&str, &ClassDef>,
    target: &ClassDef,
    held: &Component,
) -> Vec<String> {
    let Some(of) = lookup(registry, &held.type_name, &target.name, &target.imports) else {
        return Vec::new();
    };
    if of.kind != ClassKind::Record {
        return Vec::new();
    }
    super::record_fields::handed_record_fields(registry, of)
}

/// A copy of a function that was handed another function, with the
/// function input gone.
///
/// The copy takes ordinary numbers where the target's filled-in
/// inputs were, and every call to the vanished input is rewritten
/// into a direct call of the target: the free arguments where the
/// body wrote them, the filled ones from the new inputs. What comes
/// back is the copy and the arguments the outer call should now be
/// made with - the partial argument dropped, the filled-in
/// expressions appended in the order the copy declares them.
///
/// The new inputs are named after the input they replace - `f.A` for
/// what `f`'s target called `A` - because a body of any size has
/// locals of its own, and Brent's method has an `s` exactly where a
/// caller writes `s=-y_zero`. A frame is a map of strings, so a dot
/// in the name is nothing to it and everything to the collision.
fn specialized(
    class: &ClassDef,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Result<(ClassDef, Vec<Expr>), String> {
    let (mut copy, mut rest) = specialized_as(class, args, registry, scope, imports, true)?;
    // A call may hand over a second function beside the first.
    while !one_free_input()
        && rest
            .iter()
            .any(|arg| matches!(arg, Expr::Call(head, _) if head == PARTIAL_CALL))
    {
        (copy, rest) = specialized_as(&copy, &rest, registry, scope, imports, true)?;
    }
    Ok((copy, rest))
}

/// A body carried out to the walk with every function it hands over
/// specialized the way an inlined one is.
///
/// Specializing happens where a call is expanded, and a body that is
/// walked rather than inlined is never expanded: its statements are
/// carried as written. So a hand-over inside it reached the run as the
/// partial call itself, and the walk read the handed function's name
/// as a variable. The reference air solves for a temperature with a
/// residual that calls the saturation limit, and the saturation limit
/// solves for its own temperature with a local function: the outer
/// solve was specialized, its residual walked, and the inner one lost,
/// as `unknown variable Tsub_res`. A hand-over this cannot specialize
/// is left exactly as written, for the walk to refuse by name.
pub(super) fn handed_over_in_walked_body(
    body: &[Statement],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Vec<Statement> {
    if walked_hand_over_off() {
        return body.to_vec();
    }
    calls_rewritten(body, &|head, args| {
        let named = named_functions_handed(head, args, registry, scope, imports, &[]);
        let args = named.as_deref().unwrap_or(args);
        let hands = |arg: &Expr| matches!(arg, Expr::Call(held, _) if held == PARTIAL_CALL);
        // One given by the name of its input goes to its place first.
        let in_order = (!handed_bindings_left()
            && args
                .iter()
                .any(|arg| matches!(arg, Expr::NamedArg(_, value) if hands(value))))
        .then(|| named_in_order(lookup(registry, head, scope, imports)?, registry, args))
        .flatten();
        let args = in_order.as_deref().unwrap_or(args);
        if !args.iter().any(hands) {
            return None;
        }
        let class = lookup(registry, head, scope, imports)?;
        if class.kind != ClassKind::Function {
            return None;
        }
        let own = receiver_under_its_package(head, class, registry, scope, imports);
        let class = own.as_ref().unwrap_or(class);
        let (copy, rest) = specialized(class, args, registry, scope, imports).ok()?;
        let name = copy.name.clone();
        super::statements::remember_specialization(copy);
        Some(Expr::Call(name, rest))
    })
}

/// Whether a function that receives another reads the constants of the
/// package that wrote it, and an imported one is handed over with those:
/// `OXIDELICA_RECEIVERS_FORGET=1`.
pub(super) fn receivers_forget() -> bool {
    static FORGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORGET.get_or_init(|| std::env::var_os("OXIDELICA_RECEIVERS_FORGET").is_some())
}

/// The function `written` names as the package it was asked through has it:
/// `L1.to(s, x)` where `package L1 = L2(c = 2)` reads the `c` of `L1`.
/// Nothing where that package changes nothing the body reads.
fn receiver_under_its_package(
    written: &str,
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<ClassDef> {
    use super::inlining::AskedAs;
    if receivers_forget() {
        return None;
    }
    let _asked = written
        .rsplit_once('.')
        .filter(|(head, _)| !AskedAs::head_is_own_path(&class.name, head))
        .and_then(|(head, _)| {
            let package = lookup(registry, head, scope, imports)?;
            AskedAs::through(head, package, registry, scope, imports)
        });
    let _named = AskedAs::by_another_name(written, class, registry, scope, imports);
    receiver_under_the_mark(class, registry)
}

/// A function that receives another, as the package on the mark has it, and
/// what it calls as that package has those.
fn receiver_under_the_mark(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
) -> Option<ClassDef> {
    let pair = super::carried::handed_under_mark(class, registry)?;
    let mut copy = class.clone();
    let under = pair.strip_prefix(&class.name)?;
    copy.name = format!("{}{}", class.name, under.replace('.', "@"));
    let mut own: Vec<String> = super::inlining::function_components(registry, class, 0)
        .into_iter()
        .map(|held| held.name)
        .collect();
    counters_of(&class.algorithm, &mut own);
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let called = |head: &str, args: &[Expr]| {
        if own.contains(&head) {
            return None;
        }
        called_under_the_mark(head, args, class, registry, &own)
    };
    let settled = |value: &Expr| {
        let value = super::constants::substitute_class_constants(
            value,
            registry,
            &class.name,
            &class.imports,
            &own,
        );
        call_rewritten(&value, &called)
    };
    // A body that comes back to itself calls the copy it is part of.
    COPYING.with(|held| held.borrow_mut().push((copy.name.clone(), false)));
    copy.algorithm = body_rewritten(&class.algorithm, &settled, &called);
    for held in &mut copy.components {
        held.binding = held.binding.as_ref().map(settled);
        held.start = held.start.as_ref().map(settled);
    }
    let came_back = COPYING
        .with(|held| held.borrow_mut().pop())
        .is_some_and(|(_, called)| called);
    if came_back {
        super::statements::remember_specialization(copy.clone());
    }
    Some(copy)
}

/// A call `class` makes, as the package on the mark has what it calls: the
/// name of the pair, or of a copy where that one receives a function too.
fn called_under_the_mark(
    head: &str,
    args: &[Expr],
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    own: &[&str],
) -> Option<Expr> {
    let callee = lookup(registry, head, &class.name, &class.imports)
        .filter(|callee| callee.kind == ClassKind::Function)?;
    let receives = super::inlining::function_components(registry, callee, 0)
        .iter()
        .any(|held| {
            held.causality == Causality::Input
                && !is_primitive(&held.type_name)
                && lookup(registry, &held.type_name, &callee.name, &callee.imports)
                    .is_some_and(|of| of.kind == ClassKind::Function)
        });
    let Some(pair) = super::carried::handed_under_mark(callee, registry) else {
        // One written inside the receiver is not inside the copy.
        let inside = callee.name.strip_prefix(&class.name)?.starts_with('.');
        return inside.then(|| Expr::Call(callee.name.clone(), args.to_vec()));
    };
    if !receives {
        return Some(Expr::Call(pair, args.to_vec()));
    }
    let under = pair.strip_prefix(&callee.name)?;
    let name = format!("{}{}", callee.name, under.replace('.', "@"));
    if being_copied(&name) {
        return Some(Expr::Call(name, args.to_vec()));
    }
    let copy = receiver_under_the_mark(callee, registry)?;
    let named = named_functions_handed(head, args, registry, &class.name, &class.imports, own);
    let args = named.as_deref().unwrap_or(args);
    // One of its own it hands over goes in here, where its name is known.
    // The one it was given itself goes in where that one is.
    let hands = |arg: &Expr| matches!(arg, Expr::Call(held, _) if held == PARTIAL_CALL);
    let (copy, rest) = match args.iter().any(hands) {
        true => specialized(&copy, args, registry, &class.name, &class.imports).ok()?,
        false => (copy, args.to_vec()),
    };
    let name = copy.name.clone();
    super::statements::remember_specialization(copy);
    Some(Expr::Call(name, rest))
}

/// Whether a function is handed over only as `function f()`, and there not
/// from inside a component: `OXIDELICA_BARE_FUNCTIONS_REFUSED=1`.
pub(super) fn bare_functions_refused() -> bool {
    static REFUSED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *REFUSED.get_or_init(|| std::env::var_os("OXIDELICA_BARE_FUNCTIONS_REFUSED").is_some())
}

/// Whether the second of two functions handed on to a third is left
/// standing: `OXIDELICA_HANDED_TWICE_LOST=1`.
fn handed_twice_lost() -> bool {
    static LOST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LOST.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_TWICE_LOST").is_some())
}

/// Whether a function reached by another name is not handed over from
/// inside a component: `OXIDELICA_HANDED_ALIASES_LEFT=1`.
fn handed_aliases_left() -> bool {
    static LEFT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEFT.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_ALIASES_LEFT").is_some())
}

/// Whether a function handed over reads the constants of its model as one
/// for all instances: `OXIDELICA_HANDED_CONSTANTS_ONE=1`.
fn handed_constants_one() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_CONSTANTS_ONE").is_some())
}

/// Whether the functions a handed-over one calls read the constants of its
/// model as one for all instances: `OXIDELICA_HANDED_CALLEES_ONE=1`.
fn handed_callees_one() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_CALLEES_ONE").is_some())
}

thread_local! {
    /// The copies being made for an instance, and whether each was called
    /// from inside itself on the way.
    static COPYING: std::cell::RefCell<Vec<(String, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether the copy `name` is being made one storey up, which is told that
/// it was called from inside itself.
fn being_copied(name: &str) -> bool {
    COPYING.with(|held| {
        let mut held = held.borrow_mut();
        let at = held.iter_mut().find(|(made, _)| made == name);
        at.map(|(_, called)| *called = true).is_some()
    })
}

/// Whether a function handed over from a package written short reads the
/// values of the package that one stands for:
/// `OXIDELICA_HANDED_PAST_ITS_PACKAGE=1`.
fn handed_past_its_package() -> bool {
    static PAST: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PAST.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_PAST_ITS_PACKAGE").is_some())
}

/// Whether `found` is exactly what an alias or a redeclaration put in the
/// place of `named`, with nothing filled in on the way: its whole name then
/// says all that the short one did.
pub(super) fn plainly_replaced(
    found: &ClassDef,
    named: &str,
    imports: &[(String, String)],
) -> bool {
    if handed_aliases_left() {
        return false;
    }
    let (head, rest) = match named.split_once('.') {
        Some((head, rest)) => (head, Some(rest)),
        None => (named, None),
    };
    let Some((_, target)) = imports.iter().find(|(local, _)| local == head) else {
        return false;
    };
    let whole = match rest {
        Some(rest) => format!("{target}.{rest}"),
        None => target.clone(),
    };
    whole == found.name && super::statements::nothing_written_on(head, target)
}

/// Whether a function put in place of another with values of its own is
/// not handed over from a component: `OXIDELICA_HANDED_VALUES_LEFT=1`.
pub(super) fn handed_values_left() -> bool {
    static LEFT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEFT.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_VALUES_LEFT").is_some())
}

/// The values a function was put in place of `named` with, which go with it
/// where it is handed over: `redeclare function s = k2(k = 4)`.
pub(super) fn replaced_with_values(
    found: &ClassDef,
    named: &str,
    imports: &[(String, String)],
) -> Option<Vec<(String, Expr)>> {
    if handed_values_left() || handed_aliases_left() {
        return None;
    }
    let (_, target) = imports.iter().find(|(local, _)| local == named)?;
    (*target == found.name)
        .then(|| super::statements::literals_written_on(named))
        .flatten()
}

/// The name a function is handed over by from the instance being built:
/// its own, or that of a copy holding the constants of this instance
/// where it reads any, since another instance may have others.
pub(super) fn handed_from_here(found: &ClassDef, registry: &HashMap<&str, &ClassDef>) -> String {
    let path = super::enclosing_models::path_here()
        .filter(|_| !handed_constants_one())
        .filter(|_| super::enclosing_models::stands_in_a_model(registry, &found.name));
    let Some(path) = path else {
        return found.name.clone();
    };
    let mut copy = found.clone();
    // The path goes behind the name, where a dot would end the scope. What
    // stands for the dot is no letter of a name: `a.b` and `a_b` are two
    // instances.
    copy.name = format!("{}@{}", found.name, path.replace('.', "@"));
    // A body that comes back to itself calls the copy it is part of.
    if being_copied(&copy.name) {
        return copy.name;
    }
    COPYING.with(|held| held.borrow_mut().push((copy.name.clone(), false)));
    let mut own: Vec<String> = super::inlining::function_components(registry, found, 0)
        .into_iter()
        .map(|held| held.name)
        .collect();
    counters_of(&found.algorithm, &mut own);
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    // What it calls in turn may read the constants of this instance too.
    let called = |head: &str, args: &[Expr]| {
        if handed_callees_one() || own.contains(&head) {
            return None;
        }
        let callee = lookup(registry, head, &found.name, &found.imports)
            .filter(|callee| callee.kind == ClassKind::Function)?;
        let name = handed_from_here(callee, registry);
        (name != callee.name).then(|| Expr::Call(name, args.to_vec()))
    };
    let settled = |value: &Expr| {
        let value = super::constants::substitute_class_constants(
            value,
            registry,
            &found.name,
            &found.imports,
            &own,
        );
        call_rewritten(&value, &called)
    };
    copy.algorithm = body_rewritten(&found.algorithm, &settled, &called);
    for held in &mut copy.components {
        held.binding = held.binding.as_ref().map(settled);
        held.start = held.start.as_ref().map(settled);
    }
    let reads_none = format!("{:?}{:?}", copy.algorithm, copy.components)
        == format!("{:?}{:?}", found.algorithm, found.components);
    let came_back = COPYING
        .with(|held| held.borrow_mut().pop())
        .is_some_and(|(_, called)| called);
    if reads_none && !came_back {
        return found.name.clone();
    }
    let name = copy.name.clone();
    super::statements::remember_specialization(copy);
    name
}

/// The names the loops of a body count by.
fn counters_of(body: &[Statement], found: &mut Vec<String>) {
    for statement in body {
        match statement {
            Statement::For(counter, _, inside) => {
                found.push(counter.clone());
                counters_of(inside, found);
            }
            Statement::While(_, inside) => counters_of(inside, found),
            Statement::If(branches) | Statement::When(branches) => {
                for branch in branches {
                    counters_of(&branch.body, found);
                }
            }
            Statement::Assign(..)
            | Statement::TupleAssign(..)
            | Statement::Assert(..)
            | Statement::Call(..)
            | Statement::Break
            | Statement::Return => {}
        }
    }
}

/// The arguments of a call with every function given by its bare name
/// written as `function f()`, or `None` where there is none (12.4.2: a
/// function name is an argument too, of an input that is declared by a
/// function). `ap(sx, 3)` was refused by the name of the input, as an
/// unknown function. Asked of the input first, since only one declared by
/// a function takes a function, and any other name stays the value it is.
pub(super) fn named_functions_handed(
    called: &str,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    shadow: &[&str],
) -> Option<Vec<Expr>> {
    let bare = |arg: &Expr| match arg {
        Expr::Ref(_) => true,
        Expr::NamedArg(_, value) => matches!(&**value, Expr::Ref(_)),
        _ => false,
    };
    if !args.iter().any(bare) || bare_functions_refused() {
        return None;
    }
    let class = lookup(registry, called, scope, imports)
        .filter(|class| class.kind == ClassKind::Function)?;
    let held = super::inlining::function_components(registry, class, 0);
    let inputs: Vec<&Component> = held
        .iter()
        .filter(|held| held.causality == Causality::Input)
        .collect();
    let takes_one = |input: &Component| {
        !is_primitive(&input.type_name)
            && lookup(registry, &input.type_name, &class.name, &class.imports)
                .is_some_and(|of| of.kind == ClassKind::Function)
    };
    let as_handed = |input: Option<&&Component>, value: &Expr| -> Option<Expr> {
        let Expr::Ref(name) = value else {
            return None;
        };
        // A component of that name is nearer than any function.
        if shadow.contains(&name.as_str())
            || super::constants::declared_in(
                registry,
                name.split('.').next().unwrap_or(name),
                scope,
            )
        {
            return None;
        }
        let given = lookup(registry, name, scope, imports)?;
        (takes_one(input?) && given.kind == ClassKind::Function)
            .then(|| Expr::Call(PARTIAL_CALL.to_string(), vec![value.clone()]))
    };
    let mut any = false;
    let handed = args
        .iter()
        .enumerate()
        .map(|(at, arg)| {
            let written = match arg {
                Expr::NamedArg(name, value) => {
                    as_handed(inputs.iter().find(|input| input.name == *name), value)
                        .map(|value| Expr::NamedArg(name.clone(), std::sync::Arc::new(value)))
                }
                _ => as_handed(inputs.get(at), arg),
            };
            any |= written.is_some();
            written.unwrap_or_else(|| arg.clone())
        })
        .collect();
    any.then_some(handed)
}

/// Whether a hand-over inside a walked body is left as the partial call
/// it was written as. `OXIDELICA_NO_WALKED_HAND_OVER` keeps that, so
/// that one binary gives both numbers.
fn walked_hand_over_off() -> bool {
    std::env::var_os("OXIDELICA_NO_WALKED_HAND_OVER").is_some()
}

/// Whether a function handed on to another is left standing, as it was
/// before. `OXIDELICA_NO_HANDING_ON` is kept so that one binary can be
/// measured against itself over the whole library.
fn handing_on_off() -> bool {
    std::env::var_os("OXIDELICA_NO_HANDING_ON").is_some()
}

thread_local! {
    /// The copies whose bodies are being written right now, by name.
    /// A copy that hands the function on to itself finds its own name
    /// here and calls itself instead of being made again.
    static MAKING: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Whether a function handed over has its first input free and no other,
/// and whatever else is written in a call to it is dropped:
/// `OXIDELICA_ONE_FREE_INPUT=1`, the old reading.
fn one_free_input() -> bool {
    static ONE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ONE.get_or_init(|| std::env::var_os("OXIDELICA_ONE_FREE_INPUT").is_some())
}

/// Whether what is left free of `target` is what the input `asked` of
/// `class` is called with (12.4.2, definition 6.8): the inputs of its type
/// first, by name and in order, and nothing further without a default.
fn fits_the_function_asked_for(
    class: &ClassDef,
    asked: &Component,
    target: &ClassDef,
    free: &[&Component],
    filled: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
) -> Result<(), String> {
    for arg in filled {
        match arg {
            Expr::NamedArg(..) => {}
            _ => {
                return Err(format!(
                    "`{}` is handed over with an argument that names no input",
                    target.name
                ))
            }
        }
    }
    let Some(kind) = lookup(registry, &asked.type_name, &class.name, &class.imports) else {
        return Ok(());
    };
    let wanted = super::inlining::function_components(registry, kind, 0);
    let wanted: Vec<&Component> = wanted
        .iter()
        .filter(|held| held.causality == Causality::Input)
        .collect();
    let fits = wanted.len() <= free.len()
        && wanted
            .iter()
            .zip(free)
            .all(|(one, other)| one.name == other.name);
    if !fits {
        return Err(format!(
            "`{}` cannot stand for `{}` of `{}`: a `{}` is called with ({}), and what is left \
             free of it is ({})",
            target.name,
            asked.name,
            class.name,
            kind.name,
            listed(&wanted),
            listed(free),
        ));
    }
    match free[wanted.len()..]
        .iter()
        .find(|held| held.binding.is_none() && held.start.is_none())
    {
        Some(held) => Err(format!(
            "`{}` handed over for `{}` of `{}` leaves its input `{}` without a value",
            target.name, asked.name, class.name, held.name
        )),
        None => Ok(()),
    }
}

/// The names of these inputs, one after another.
fn listed(inputs: &[&Component]) -> String {
    let names: Vec<&str> = inputs.iter().map(|held| held.name.as_str()).collect();
    names.join(", ")
}

/// The arguments `target` is called with where a body wrote a call to the
/// function it was handed: what was filled in keeps its place, what was
/// written goes to the free inputs in order or by name, and an input
/// neither gave stands at its default.
fn with_the_free_inputs(
    inputs: &[&Component],
    target: &ClassDef,
    written: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    filled: impl Fn(&Component) -> Option<Expr>,
) -> Result<Vec<Expr>, String> {
    let mut in_order = written
        .iter()
        .take_while(|arg| !matches!(arg, Expr::NamedArg(..)));
    let by_name = |wanted: &str| {
        written.iter().find_map(|arg| match arg {
            Expr::NamedArg(name, value) if name == wanted => Some((**value).clone()),
            _ => None,
        })
    };
    let mut known: HashMap<String, Expr> = HashMap::new();
    let mut all = Vec::with_capacity(inputs.len());
    for held in inputs {
        let value = filled(held)
            .or_else(|| in_order.next().cloned())
            .or_else(|| by_name(&held.name));
        let value = match (value, held.binding.as_ref().or(held.start.as_ref())) {
            (Some(value), _) => value,
            // A default is written where the function is, and may read
            // the inputs before it.
            (None, Some(default)) => super::names::substitute_refs(
                &super::constants::substitute_class_constants(
                    default,
                    registry,
                    &target.name,
                    &target.imports,
                    &[],
                ),
                &known,
            ),
            (None, None) => {
                return Err(format!(
                    "`{}` is called without a value for its input `{}`",
                    target.name, held.name
                ))
            }
        };
        known.insert(held.name.clone(), value.clone());
        all.push(value);
    }
    if in_order.next().is_some() {
        return Err(format!(
            "`{}` is called with too many arguments",
            target.name
        ));
    }
    Ok(all)
}

/// [`specialized`], saying whether the body is to be written at all.
/// A copy already being written is asked only for the arguments its
/// call is to be made with, and its body is left to the writer.
fn specialized_as(
    class: &ClassDef,
    args: &[Expr],
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    whole: bool,
) -> Result<(ClassDef, Vec<Expr>), String> {
    // Which argument is the function, and which input it lands on.
    let at = args
        .iter()
        .position(|arg| matches!(arg, Expr::Call(head, _) if head == PARTIAL_CALL))
        .ok_or("no function was handed over")?;
    let Expr::Call(_, partial) = &args[at] else {
        return Err("no function was handed over".to_string());
    };
    let (target, filled) = partial
        .split_first()
        .ok_or("a handed-over function with no name")?;
    let Expr::Ref(target) = target else {
        return Err(format!(
            "a handed-over function has to be named, found {target:?}"
        ));
    };
    // The target is resolved where the call was written: the model
    // wrote that name in its own scope, and the receiving function
    // never heard of it.
    let of_an_instance;
    let named = target;
    // One handed on is named by its pair, which says its package already.
    let paired = match receivers_forget() {
        true => None,
        false => super::carried::carried_pair(target),
    };
    let of_a_pair = paired
        .as_ref()
        .and_then(|(body, _)| registry.get(body.as_str()).copied());
    let target = match of_a_pair.or_else(|| lookup(registry, target, scope, imports)) {
        Some(found) => found,
        None => {
            of_an_instance = super::statements::specialization(target.trim_start_matches('.'))
                .ok_or_else(|| format!("`{target}` is handed over and is not a function here"))?;
            &of_an_instance
        }
    };
    // What the copy calls the target by: the pair's name, where the
    // medium the hand-over was asked under changes what the target
    // reads, so that its body is carried under that medium. The name
    // the copy is made under carries the same pair, so two media over
    // one base make two copies, as they make two sets of numbers.
    // `L.v` where `package L = L2(c = 2)` is asked under `L`, as a call
    // written so is, and only it: the receiving function is not of `L`.
    let called = {
        let _asked = named
            .rsplit_once('.')
            .filter(|(head, _)| {
                !handed_past_its_package()
                    && !super::inlining::AskedAs::head_is_own_path(&target.name, head)
            })
            .and_then(|(head, _)| {
                let package = lookup(registry, head, scope, imports)?;
                super::inlining::AskedAs::through(head, package, registry, scope, imports)
            });
        let _named = (!handed_past_its_package()).then(|| {
            super::inlining::AskedAs::by_another_name(named, target, registry, scope, imports)
        });
        match of_a_pair {
            Some(_) => named.clone(),
            None => super::carried::handed_under_mark(target, registry)
                .unwrap_or_else(|| target.name.clone()),
        }
    };
    // Through the gatherer: a receiving function may be written
    // `redeclare function extends` and take its inputs from a base,
    // and the one being replaced is found by position among them.
    let held = super::inlining::function_components(registry, class, 0);
    let inputs: Vec<&Component> = held
        .iter()
        .filter(|held| held.causality == Causality::Input)
        .collect();
    let replaced = inputs
        .get(at)
        .ok_or_else(|| format!("`{}` takes no argument in that place", class.name))?
        .name
        .clone();
    // What the target takes, and which of those the call filled in.
    let said = |wanted: &str| -> Option<Expr> {
        filled.iter().find_map(|arg| match arg {
            Expr::NamedArg(name, value) if name == wanted => Some((**value).clone()),
            _ => None,
        })
    };
    // The target's own inputs, in order. The first is the free one -
    // what the receiver calls the function with - and the rest are
    // either filled in at the call or left at their defaults.
    // The target's inputs, its bases included: the standard library
    // writes `extends partialScalarFunction` and inherits the very
    // input the receiver will call it with.
    let target_held = match one_free_input() {
        true => super::inlining::with_inherited_components(target, registry),
        false => super::inlining::function_components(registry, target, 0),
    };
    let target_inputs: Vec<&Component> = target_held
        .iter()
        .filter(|held| held.causality == Causality::Input)
        .collect();
    let (free, bound): (Vec<&Component>, Vec<&Component>) = match one_free_input() {
        true => target_inputs.iter().copied().enumerate().fold(
            (Vec::new(), Vec::new()),
            |(mut free, mut bound), (seat, held)| {
                match seat {
                    0 => free.push(held),
                    _ => bound.push(held),
                }
                (free, bound)
            },
        ),
        false => target_inputs
            .iter()
            .partition(|held| said(&held.name).is_none()),
    };
    if free.is_empty() {
        return Err(format!("`{}` takes nothing to be solved for", target.name));
    }
    if !one_free_input() {
        if let Some(name) = filled.iter().find_map(|arg| match arg {
            Expr::NamedArg(name, _) if !bound.iter().any(|held| held.name == *name) => Some(name),
            _ => None,
        }) {
            return Err(format!(
                "`{}` is handed over with `{name}` filled in and has no such input",
                target.name
            ));
        }
        fits_the_function_asked_for(class, inputs[at], target, &free, filled, registry)?;
    }
    // Which inputs were filled in tells two copies of one pair apart.
    let usual = bound.len() + 1 == target_inputs.len() && free[0].name == target_inputs[0].name;
    let filled_names = match usual || one_free_input() {
        true => String::new(),
        false => format!("${}", listed(&bound).replace(", ", "$")),
    };
    // And which input it took tells them apart where several take a
    // function: `both(g, f)` and `both(f, g)` in one body are two copies.
    let seat_of = |receiver: &ClassDef, seat: usize| -> String {
        let held = super::inlining::function_components(registry, receiver, 0);
        let takes_one: Vec<&str> = held
            .iter()
            .filter(|held| held.causality == Causality::Input)
            .enumerate()
            .filter(|(at, held)| {
                *at == seat
                    || !is_primitive(&held.type_name)
                        && lookup(registry, &held.type_name, &receiver.name, &receiver.imports)
                            .is_some_and(|of| of.kind == ClassKind::Function)
            })
            .map(|(at, held)| if at == seat { held.name.as_str() } else { "" })
            .collect();
        match takes_one.len() > 1 && !handed_twice_lost() {
            true => format!("${}", takes_one.concat()),
            false => String::new(),
        }
    };
    let called_in = |receiver: &ClassDef, seat: usize| -> String {
        format!(
            "{}{}${}{filled_names}",
            receiver.name,
            seat_of(receiver, seat),
            called.replace('.', "_")
        )
    };
    let mut copy = class.clone();
    let mut extra: Vec<Component> = Vec::new();
    let mut appended: Vec<Expr> = Vec::new();
    // Which of the filled-in inputs were taken apart into their
    // fields, so the call the body writes names exactly what the copy
    // declares. Deciding that twice, once here and once where the
    // call is rewritten, is how a record whose value was not written
    // out came to be named as fields the copy never declared.
    let mut split: HashMap<String, Vec<String>> = HashMap::new();
    for held in &bound {
        let Some(value) = said(&held.name) else {
            continue;
        };
        // A record may be handed over under its bare name -
        // `function f(data = data)`, where `data` is a constant of the
        // package the call was written in. Nothing before this asked
        // what such a name stands for, so the copy declared one input
        // and the call handed it one name that no flat model
        // declares: `unknown variable `data``. A record is carried
        // here as its fields and always has been; the only thing
        // missing was saying which fields a bare name means. The
        // value stays whatever it was for anything that is not a
        // record, so this adds a reading rather than changing one.
        let value = match (&value, bare_records_off()) {
            (Expr::Ref(named), false) => {
                let fields = handed_record_fields(registry, target, held);
                match fields.is_empty() {
                    true => value.clone(),
                    // Each field is read where the call was written:
                    // a package's record constant has its value from
                    // whatever the package it was gathered under says,
                    // and a bare field name means nothing further on.
                    false => Expr::Array(
                        fields
                            .iter()
                            .map(|field| {
                                let whole = format!("{named}.{field}");
                                // A field that is an element of an
                                // array is read off the array: the
                                // scalar road splits a name on its
                                // last dot, and `data.alow[1]` has
                                // its subscript on the far side of
                                // that dot, so it asked for a member
                                // called `alow[1]` and heard nothing.
                                super::constants::constant_element(&whole, registry, scope, imports)
                                    .unwrap_or_else(|| {
                                        super::constants::substitute_scalar_class_constants(
                                            &Expr::Ref(whole),
                                            registry,
                                            scope,
                                            imports,
                                        )
                                    })
                            })
                            .collect(),
                    ),
                }
            }
            _ => value,
        };
        let mut carried = (*held).clone();
        carried.name = format!("{replaced}.{}", held.name);
        carried.binding = None;
        // A record filled in at the hand-over arrives written out as
        // its fields, and a copy that declares it as one record has
        // one name where the call has several numbers. Each field is
        // declared and handed over on its own, so the copy's inputs
        // and the call's arguments count the same.
        if let Expr::Array(items) = &value {
            let fields = handed_record_fields(registry, target, held);
            if fields.len() == items.len() && !fields.is_empty() {
                split.insert(held.name.clone(), fields.clone());
                for (field, item) in fields.iter().zip(items) {
                    let mut one = (*held).clone();
                    one.name = format!("{replaced}.{}.{field}", held.name);
                    one.type_name = "Real".to_string();
                    one.binding = None;
                    extra.push(one);
                    appended.push(item.clone());
                }
                continue;
            }
        }
        extra.push(carried);
        appended.push(value);
    }
    // The call the body writes as `f(x)` becomes the target called
    // with everything, positionally, in the order it declares them.
    let unfilled: std::cell::RefCell<Option<String>> = std::cell::RefCell::new(None);
    let rewritten = |written: &[Expr]| -> Expr {
        if !one_free_input() {
            return with_the_free_inputs(&target_inputs, target, written, registry, |held| {
                said(&held.name)?;
                let whole = format!("{replaced}.{}", held.name);
                Some(match split.get(&held.name) {
                    Some(fields) => Expr::Array(
                        fields
                            .iter()
                            .map(|field| Expr::Ref(format!("{whole}.{field}")))
                            .collect(),
                    ),
                    None => Expr::Ref(whole),
                })
            })
            .map_or_else(
                |fault| {
                    unfilled.borrow_mut().get_or_insert(fault);
                    Expr::Call(called.clone(), written.to_vec())
                },
                |all| Expr::Call(called.clone(), all),
            );
        }
        let mut all: Vec<Expr> = written.to_vec();
        all.truncate(1);
        if all.is_empty() {
            all.push(Expr::Ref(free[0].name.clone()));
        }
        for held in &bound {
            // A record handed over field by field is named field by
            // field where the body passes it on: the copy declares
            // `f.data.a` and `f.data.b`, and `f.data` is a name
            // nothing gives a value to.
            if let Some(fields) = split.get(&held.name) {
                all.push(Expr::Array(
                    fields
                        .iter()
                        .map(|field| Expr::Ref(format!("{replaced}.{}.{field}", held.name)))
                        .collect(),
                ));
                continue;
            }
            all.push(match said(&held.name) {
                Some(_) => Expr::Ref(format!("{replaced}.{}", held.name)),
                None => held
                    .binding
                    .clone()
                    .or_else(|| held.start.clone())
                    .unwrap_or(Expr::Number(0.0)),
            });
        }
        Expr::Call(called.clone(), all)
    };
    if !one_free_input() && !copy.components.iter().any(|held| held.name == replaced) {
        // The input comes from a base, and what the copy extends would bring
        // it back.
        copy.components.clone_from(&held);
        copy.extends.clear();
    }
    copy.components.retain(|held| held.name != replaced);
    copy.components.extend(extra);
    let of_the_target = |head: &str, written: &[Expr]| {
        if head == replaced {
            return Some(rewritten(written));
        }
        // A function written inside the receiver is not inside the copy.
        let inside = format!("{}.{head}", class.name);
        (!one_free_input() && registry.contains_key(inside.as_str()))
            .then(|| Expr::Call(inside, written.to_vec()))
    };
    copy.algorithm = calls_rewritten(&class.algorithm, &of_the_target);
    bindings_rewritten(&mut copy, &of_the_target);
    if let Some(fault) = unfilled.into_inner() {
        return Err(fault);
    }
    // A name of its own, worked out from what went into it, so the
    // same pair is specialized once however many models ask for it.
    copy.name = called_in(class, at);
    // The body may not call the function at all and hand it on
    // instead: the adaptive quadrature gives `f` to `quadStep`, which
    // calls it and hands it to itself. Left standing, `f` is a name
    // the copy no longer declares, and the evaluator said so -
    // `unknown variable f`. The function it is handed to is
    // specialized the same way, one call deeper, with the inputs the
    // copy now declares filled in where the model filled them.
    if whole && !handing_on_off() {
        let filled_here: Vec<Expr> = bound
            .iter()
            .filter_map(|held| {
                let value = match split.get(&held.name) {
                    Some(fields) => Expr::Array(
                        fields
                            .iter()
                            .map(|field| Expr::Ref(format!("{replaced}.{}.{field}", held.name)))
                            .collect(),
                    ),
                    None => {
                        said(&held.name)?;
                        Expr::Ref(format!("{replaced}.{}", held.name))
                    }
                };
                Some(Expr::NamedArg(
                    held.name.clone(),
                    std::sync::Arc::new(value),
                ))
            })
            .collect();
        let partial = Expr::Call(
            PARTIAL_CALL.to_string(),
            std::iter::once(Expr::Ref(match receivers_forget() {
                true => target.name.clone(),
                false => called.clone(),
            }))
            .chain(filled_here)
            .collect(),
        );
        let handed_on = |head: &str, written: &[Expr]| -> Option<Expr> {
            if !written.iter().any(|arg| match arg {
                Expr::Ref(name) => *name == replaced,
                Expr::NamedArg(_, value) if !one_free_input() => {
                    matches!(&**value, Expr::Ref(name) if *name == replaced)
                }
                _ => false,
            }) {
                return None;
            }
            // The function it is handed to may be a copy already: `c2(f, g)`
            // passing `g, f` on to `comp` names, the second time round, the
            // copy of `comp` the first one made.
            let a_copy;
            let callee = match lookup(registry, head, &class.name, &class.imports) {
                Some(found) => found,
                None if handed_twice_lost() => return None,
                None => {
                    a_copy = super::statements::specialization(head)?;
                    &a_copy
                }
            };
            if callee.kind != ClassKind::Function {
                return None;
            }
            let args: Vec<Expr> = written
                .iter()
                .map(|arg| match arg {
                    Expr::Ref(name) if *name == replaced => partial.clone(),
                    Expr::NamedArg(at, value)
                        if matches!(&**value, Expr::Ref(name) if *name == replaced) =>
                    {
                        Expr::NamedArg(at.clone(), std::sync::Arc::new(partial.clone()))
                    }
                    other => other.clone(),
                })
                .collect();
            let args = match one_free_input() {
                true => args,
                false => named_in_order(callee, registry, &args).unwrap_or(args),
            };
            // A function handing itself the function it was given -
            // `quadStep` inside `quadStep` - names the copy being
            // made rather than making a second one, which would make
            // a third and never stop. One name, one copy.
            let seat = args
                .iter()
                .position(|arg| matches!(arg, Expr::Call(head, _) if head == PARTIAL_CALL))?;
            let name = called_in(callee, seat);
            if MAKING.with(|making| making.borrow().contains(&name)) {
                let (_, rest) =
                    specialized_as(callee, &args, registry, scope, imports, false).ok()?;
                return Some(Expr::Call(name, rest));
            }
            let (made, rest) = specialized(callee, &args, registry, scope, imports).ok()?;
            let made_name = made.name.clone();
            super::statements::remember_specialization(made);
            Some(Expr::Call(made_name, rest))
        };
        MAKING.with(|making| making.borrow_mut().insert(copy.name.clone()));
        copy.algorithm = calls_rewritten(&copy.algorithm, &handed_on);
        bindings_rewritten(&mut copy, &handed_on);
        MAKING.with(|making| making.borrow_mut().remove(&copy.name));
    }
    // An input the call left out stands at its own default, and it
    // has to be written down rather than passed over: the fields of
    // the handed-over record are appended after every declared input,
    // so an omitted one between them is a seat nobody filled and
    // every coefficient after it reads the one before. Brent's method
    // declares `tolerance` with a default and no medium writes it, so
    // the NASA gas arrived one seat early - a molar mass read as a
    // tolerance, and each coefficient as its neighbour. The numbers
    // that came out were wrong rather than refused, which is the worst
    // thing this compiler can do: an entropy fifteen orders too large,
    // and a bracket that reported itself as the fault.
    //
    // The default is written where the function was declared, so a
    // package constant standing in it - `tolerance = 100*eps` - is
    // read from that class rather than from the model's scope, where
    // the same spelling means nothing.
    let omitted: Vec<Expr> = inputs
        .iter()
        .skip(args.len())
        .map(|held| {
            let written = held
                .binding
                .clone()
                .or_else(|| held.start.clone())
                .unwrap_or(Expr::Number(0.0));
            super::constants::substitute_class_constants(
                &written,
                registry,
                &class.name,
                &class.imports,
                &[],
            )
        })
        .collect();
    let rest: Vec<Expr> = args
        .iter()
        .enumerate()
        .filter(|(which, _)| *which != at)
        .map(|(_, arg)| arg.clone())
        .chain(omitted)
        .chain(appended)
        .collect();
    Ok((copy, rest))
}

/// Every call in a body that `into` has an answer for, rewritten:
/// it is asked with the head and the arguments as written, and a call
/// it says nothing about is left as it was.
fn calls_rewritten(
    body: &[Statement],
    into: &impl Fn(&str, &[Expr]) -> Option<Expr>,
) -> Vec<Statement> {
    body_rewritten(body, &|e| call_rewritten(e, into), into)
}

/// Whether a function handed over is called only by statements, and by no
/// `protected Real q = g(u)`: `OXIDELICA_HANDED_BINDINGS_LEFT=1`.
fn handed_bindings_left() -> bool {
    static LEFT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LEFT.get_or_init(|| std::env::var_os("OXIDELICA_HANDED_BINDINGS_LEFT").is_some())
}

/// The same calls in what the variables of a body are declared with.
fn bindings_rewritten(class: &mut ClassDef, into: &impl Fn(&str, &[Expr]) -> Option<Expr>) {
    if handed_bindings_left() {
        return;
    }
    for held in &mut class.components {
        for value in [&mut held.binding, &mut held.start].into_iter().flatten() {
            *value = call_rewritten(value, into);
        }
    }
}

/// A body with every expression of it put through `expr`, and every call
/// standing as a statement through `into`.
fn body_rewritten(
    body: &[Statement],
    expr: &dyn Fn(&Expr) -> Expr,
    into: &dyn Fn(&str, &[Expr]) -> Option<Expr>,
) -> Vec<Statement> {
    let inner = |body: &[Statement]| body_rewritten(body, expr, into);
    let rebranch = |branches: &[StatementBranch]| -> Vec<StatementBranch> {
        branches
            .iter()
            .map(|branch| StatementBranch {
                condition: branch.condition.as_ref().map(expr),
                body: inner(&branch.body),
            })
            .collect()
    };
    body.iter()
        .map(|statement| match statement {
            Statement::Assign(name, subscripts, value) => Statement::Assign(
                name.clone(),
                subscripts.iter().map(expr).collect(),
                expr(value),
            ),
            Statement::TupleAssign(targets, value) => {
                Statement::TupleAssign(targets.clone(), expr(value))
            }
            Statement::Assert(condition, message) => {
                Statement::Assert(expr(condition), message.clone())
            }
            Statement::Call(name, args) => {
                let args: Vec<Expr> = args.iter().map(expr).collect();
                // A call standing as a statement is a call like any
                // other to whoever renames it.
                match into(name, &args) {
                    Some(Expr::Call(renamed, args)) => Statement::Call(renamed, args),
                    _ => Statement::Call(name.clone(), args),
                }
            }
            Statement::If(branches) => Statement::If(rebranch(branches)),
            Statement::When(branches) => Statement::When(rebranch(branches)),
            Statement::For(variable, range, body) => {
                Statement::For(variable.clone(), range.as_ref().map(expr), inner(body))
            }
            Statement::While(condition, body) => Statement::While(expr(condition), inner(body)),
            Statement::Break => Statement::Break,
            Statement::Return => Statement::Return,
        })
        .collect()
}

/// The same rewrite inside one expression.
fn call_rewritten(expr: &Expr, into: &impl Fn(&str, &[Expr]) -> Option<Expr>) -> Expr {
    if let Expr::Call(head, args) = expr {
        if one_free_input() {
            if let Some(rewritten) = into(head, args) {
                return rewritten;
            }
        } else {
            // The calls written among the arguments are calls as well.
            let args: Vec<Expr> = args.iter().map(|arg| call_rewritten(arg, into)).collect();
            return into(head, &args).unwrap_or_else(|| Expr::Call(head.clone(), args));
        }
    }
    expr.map_children(&mut |held| call_rewritten(held, into))
}

/// Refuses `size` of a name this layer knows only as a record.
///
/// Such a name spreads into the fields of one record, so its shape is
/// the number of fields. That number was answered as the length of an
/// array: an array of records that had lost its length on the way down
/// a modifier gave `size(vr, 1)` as three for a record of three, and a
/// `Complex` as two. The model ran with a wrong number and nothing was
/// said. A record is not an array either, so `size` of one is owed a
/// refusal, and one that names the variable. `OXIDELICA_SIZE_OF_FIELDS`
/// brings the old reading back so one binary can give both numbers.
fn fields_are_not_a_length(arg: &Expr, shapes: &Shapes) -> Result<(), String> {
    let Expr::Ref(name) = arg else {
        return Ok(());
    };
    if shapes.sizes.contains_key(name)
        || !shapes.records.contains_key(name)
        || std::env::var_os("OXIDELICA_SIZE_OF_FIELDS").is_some()
    {
        return Ok(());
    }
    Err(format!(
        "`size` of `{name}`, which is known here only as one record of `{}` and not as an \
         array with a length",
        shapes.records[name]
    ))
}

/// Whether a call left standing is walked as it was before, reading
/// the constants of the package that wrote the body whatever medium it
/// was asked under. `OXIDELICA_WALKED_MEDIUM_CONSTANTS_UNCHECKED` keeps
/// that, so that one binary gives both numbers.
fn walked_medium_constants_checked() -> bool {
    std::env::var_os("OXIDELICA_WALKED_MEDIUM_CONSTANTS_UNCHECKED").is_none()
}

/// Whether the constants a walked body's locals are bound to are asked
/// about as its statements are. `OXIDELICA_WALKED_BINDINGS_UNCHECKED`
/// asks only the statements, as before, so that one binary gives both
/// numbers.
fn walked_bindings_checked() -> bool {
    std::env::var_os("OXIDELICA_WALKED_BINDINGS_UNCHECKED").is_none()
}

/// Whether every name a walked body reads differently under its medium's
/// mark and without it is printed, whatever the two readings are.
/// `OXIDELICA_SHOW_WALK_READINGS` turns it on; it measures how many
/// bodies a walk told its medium would change, and decides nothing.
fn walk_readings_shown() -> bool {
    std::env::var_os("OXIDELICA_SHOW_WALK_READINGS").is_some()
}

/// A reading as the print of [`walk_readings_shown`] names it: a number
/// by its value, anything else by its kind and its spelling.
pub(super) fn reading_kind(reading: &Expr) -> String {
    match reading {
        Expr::Number(value) => format!("number {value}"),
        Expr::Ref(name) => format!("name `{name}`"),
        other => format!("expression {other:?}"),
    }
}

thread_local! {
    /// What [`constant_the_walk_misreads`] found, by body and by the
    /// medium it was asked under. Held for as long as one registry
    /// stands and cleared with it.
    /// The bodies [`constant_the_walk_misreads`] is in the middle of
    /// asking about, by body and medium, innermost last.
    static ASKING: std::cell::RefCell<Vec<(String, String, bool)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    pub(super) static MISREAD: std::cell::RefCell<HashMap<(String, String, bool), Option<String>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// A constant a body left for the run to walk would read wrongly.
///
/// A call left standing is carried to the walk under the name of the
/// class that wrote it, and the walk settles the body's constants
/// there. Asked under a medium that gave one of them another value -
/// `package Med extends Base(k = 2)` and `Med.w(x)` with `w` written in
/// `Base` - the walk read the base's `k = 1` and answered with it,
/// without a word, where the same body inlined gave the medium's 2.
/// Until the walk is told which medium a body was asked under, such a
/// call is refused here, naming the constant and both of its values.
/// The bodies the walk reaches from this one are asked as well, since
/// the constant may be read one call further down.
///
/// Only a constant that comes to a number both ways. One that the walk
/// cannot settle at all is refused by the walk as a name it does not
/// know, which is loud already; this is for the case that is not.
pub(super) fn constant_the_walk_misreads(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    itself_carried: bool,
) -> Option<String> {
    if !walked_medium_constants_checked() {
        return None;
    }
    let mark = inlining::asked_as_mark();
    if mark.is_empty() {
        return None;
    }
    let stands = super::lookup::REGISTRY_STANDS.with(|stands| stands.get());
    let world = super::enclosing_models::world(registry, &[&class.name, &mark]);
    let key = (class.name.clone(), mark.clone() + &world, itself_carried);
    if stands {
        if let Some(found) = MISREAD.with(|held| held.borrow().get(&key).cloned()) {
            return found;
        }
    }
    // Settling a local's binding may inline a call, and the inlining
    // asks this again of the same body under the same medium: the
    // question already being answered one storey up is not asked twice.
    if ASKING.with(|asking| asking.borrow().contains(&key)) {
        return None;
    }
    ASKING.with(|asking| asking.borrow_mut().push(key.clone()));
    let found = misread_below(class, registry, &mark, itself_carried);
    ASKING.with(|asking| asking.borrow_mut().pop());
    if stands {
        MISREAD.with(|held| held.borrow_mut().insert(key, found.clone()));
    }
    found
}

/// Whether a body asked under `medium` reads, in its own statements or
/// its locals' bindings, a name the medium settles to another value than
/// the body's own package does - a number, a Boolean or a list of those
/// under the medium, against a different one or a bare name without it.
///
/// The question behind [`super::carried::carried_under_mark`]: such a
/// body walked under the name of the class that wrote it reads the
/// wrong value or none. Asked in the digits a parameter's road takes,
/// since that is the form the copy will be prepared in, and a list
/// counts as numbers: the one family of such bodies the library holds
/// reads `reference_X`, which is a list.
pub(super) fn reads_its_medium(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    medium: &str,
) -> bool {
    let stands = super::lookup::REGISTRY_STANDS.with(|stands| stands.get());
    let world = super::enclosing_models::world(registry, &[&class.name, medium]);
    let key = (class.name.clone(), medium.to_string() + &world);
    if stands {
        if let Some(found) = READS_MEDIUM.with(|held| held.borrow().get(&key).copied()) {
            return found;
        }
    }
    // Settling a local's binding may inline a call to this same body
    // under the same medium, which asks this again: the question
    // already being answered one storey up is not asked twice, the way
    // the guard does not ask its own twice.
    if GATING.with(|gating| gating.borrow().contains(&key)) {
        return false;
    }
    GATING.with(|gating| gating.borrow_mut().push(key.clone()));
    let found = medium_read_here(class, registry, medium);
    GATING.with(|gating| gating.borrow_mut().pop());
    if stands {
        READS_MEDIUM.with(|held| held.borrow_mut().insert(key, found));
    }
    found
}

thread_local! {
    /// The bodies [`reads_its_medium`] is in the middle of asking about,
    /// by body and medium, innermost last.
    static GATING: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// What [`reads_its_medium`] found, by body and medium, for as long
    /// as one registry stands.
    pub(super) static READS_MEDIUM: std::cell::RefCell<HashMap<(String, String), bool>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The search behind [`reads_its_medium`].
fn medium_read_here(class: &ClassDef, registry: &HashMap<&str, &ClassDef>, medium: &str) -> bool {
    fn settled(expr: &Expr) -> bool {
        match expr {
            Expr::Number(_) | Expr::Bool(_) => true,
            Expr::Array(items) => items.iter().all(settled),
            // A record the medium writes out whole - `data = {N2, O2}`,
            // each a `DataRecord(name = "N2", MM = ..., ...)` - is as
            // settled as a list of numbers: its text is the gas's name
            // and its numbers are the medium's.
            Expr::Str(_) if records_read_as_settled() => true,
            // A coefficient written `-381.8` stands in the record as a
            // negated number, which is as settled as the number.
            Expr::Neg(inner) if records_read_as_settled() => settled(inner),
            // And `R_s = R / MM` left as the division of two numbers.
            Expr::Bin(_, a, b) if records_read_as_settled() => settled(a) && settled(b),
            Expr::Call(_, args) if records_read_as_settled() && !args.is_empty() => {
                args.iter().all(|arg| match arg {
                    Expr::NamedArg(_, value) => settled(value),
                    _ => false,
                })
            }
            _ => false,
        }
    }
    let own: Vec<String> = inlining::function_components(registry, class, 0)
        .into_iter()
        .map(|component| component.name)
        .collect();
    let held: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut exprs = Vec::new();
    statement_exprs(&class.algorithm, &mut exprs);
    exprs.extend(
        class
            .components
            .iter()
            .flat_map(|component| [&component.binding, &component.start])
            .flatten(),
    );
    let mut names: Vec<&str> = Vec::new();
    for expr in &exprs {
        expr.for_each(&mut |inner| {
            if let Expr::Ref(named) = inner {
                let head = named.split('.').next().unwrap_or(named);
                if !held.contains(&head) && !names.contains(&named.as_str()) {
                    names.push(named.as_str());
                }
            }
        });
    }
    let _digits = super::constants::SettlingParameter::now();
    let reads_here = names.into_iter().any(|named| {
        let written = Expr::Ref(named.to_string());
        let read = |under: &str| {
            let _mark = inlining::AskedAs::under(under);
            constants::substitute_class_constants(
                &written,
                registry,
                &class.name,
                &class.imports,
                &held,
            )
        };
        let asked = read(medium);
        settled(&asked) && asked != read("")
    });
    if reads_here {
        return true;
    }
    // And what it calls on the medium's line, however far down: a copy
    // calls its callees under the pair's name only where they are copies
    // themselves, and one that reads the medium reached through one that
    // does not would be walked under the name that wrote it. B8 of the
    // m299 chapter: `w` reads nothing of the medium and calls `h`, whose
    // local is bound on `data.MM`.
    let mut calls = Vec::new();
    super::carried::gather_calls_in_statements(
        &class.algorithm,
        registry,
        &class.name,
        &class.imports,
        &mut calls,
    );
    for component in &class.components {
        for written in [&component.binding, &component.start].into_iter().flatten() {
            super::carried::gather_calls(
                written,
                registry,
                &class.name,
                &class.imports,
                &mut calls,
            );
        }
    }
    // And a function handed over - `solveOneNonlinearEquation(function
    // f_nonlinear(p = p, s = s, X = X), ...)` - is a call the body makes
    // as surely as one it writes out: the solver calls it back. The
    // gathering above files the solver and not what it was handed, so
    // `T_psX`, which reads nothing of its medium itself, was taken for a
    // body the medium changes nothing in. Carried under the name that
    // wrote it, it handed the base's `f_nonlinear` on, and the entropy
    // that one asks for read `data.MM`, a name nobody declares
    // (`FlueGasSixComponents`). `OXIDELICA_NO_HANDED_CALLEES` asks as
    // before.
    if std::env::var_os("OXIDELICA_NO_HANDED_CALLEES").is_none() {
        let mut handed: Vec<&str> = Vec::new();
        for expr in &exprs {
            expr.for_each(&mut |inner| {
                if let Expr::Call(head, partial) = inner {
                    if head == PARTIAL_CALL {
                        if let Some(Expr::Ref(target)) = partial.first() {
                            handed.push(target.as_str());
                        }
                    }
                }
            });
        }
        for target in handed {
            if let Some(found) = lookup(registry, target, &class.name, &class.imports) {
                if found.kind == ClassKind::Function && !calls.contains(&found.name) {
                    calls.push(found.name.clone());
                }
            }
        }
    }
    calls.into_iter().any(|called| {
        registry.get(called.as_str()).is_some_and(|callee| {
            // A callee the medium redeclared is a different body under
            // it: `setSat_T` of the interface calls the interface's
            // partial `saturationPressure`, and under R134a the call
            // means R134a's. The copy reads nothing of the medium
            // itself and is still another body.
            (super::inlining::inherited_into_open()
                && !std::ptr::eq(
                    inlining::redeclared_under(callee, registry, medium),
                    *callee,
                ))
                || super::carried::on_the_line_enclosed(callee, registry, medium)
                    && reads_its_medium(callee, registry, medium)
        })
    })
}

/// The search behind [`constant_the_walk_misreads`]: the body and every
/// body it calls, each name that is not the body's own settled under
/// the mark and without it.
fn misread_below(
    class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    mark: &str,
    itself_carried: bool,
) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut wanted = vec![(class.name.clone(), itself_carried)];
    while let Some((name, carried_itself)) = wanted.pop() {
        if seen.contains(&name) || seen.len() > MAX_DEPTH * 8 {
            continue;
        }
        seen.push(name.clone());
        let Some(body) = registry.get(name.as_str()).copied() else {
            continue;
        };
        // A body carried under its medium reads the medium's values
        // itself; what is left to ask is what it calls. So does a body
        // a carried copy calls as a copy of its own.
        let own: Vec<String> = inlining::function_components(registry, body, 0)
            .into_iter()
            .map(|component| component.name)
            .collect();
        let held: Vec<&str> = own.iter().map(String::as_str).collect();
        let mut exprs = Vec::new();
        statement_exprs(&body.algorithm, &mut exprs);
        // A local's binding is worked out by the same preparation as a
        // statement (`carried.rs`), so a constant read there is read
        // under the same name: `protected Real a = k` is `k` of the
        // author's package however the body is asked.
        let bindings: Vec<&Expr> = if walked_bindings_checked() {
            body.components
                .iter()
                .flat_map(|component| [&component.binding, &component.start])
                .flatten()
                .collect()
        } else {
            Vec::new()
        };
        exprs.extend(bindings.iter().copied());
        let mut names: Vec<&str> = Vec::new();
        for expr in &exprs {
            expr.for_each(&mut |inner| {
                if let Expr::Ref(named) = inner {
                    let head = named.split('.').next().unwrap_or(named);
                    if !held.contains(&head) && !names.contains(&named.as_str()) {
                        names.push(named.as_str());
                    }
                }
            });
        }
        if carried_itself {
            names.clear();
        }
        for named in names {
            let written = Expr::Ref(named.to_string());
            let asked = constants::substitute_class_constants(
                &written,
                registry,
                &body.name,
                &body.imports,
                &held,
            );
            let walked = {
                let _unmarked = inlining::AskedAs::under("");
                constants::substitute_class_constants(
                    &written,
                    registry,
                    &body.name,
                    &body.imports,
                    &held,
                )
            };
            if walk_readings_shown() && asked != walked {
                eprintln!(
                    "walk reading: body `{}` under `{mark}` via `{}`: `{named}` asked {} walked {}",
                    body.name,
                    class.name,
                    reading_kind(&asked),
                    reading_kind(&walked)
                );
            }
            if let (Expr::Number(asked), Expr::Number(walked)) = (&asked, &walked) {
                if asked != walked {
                    return Some(format!(
                        "`{}` is left for the run to walk under `{mark}`, and the walk would read \
                         `{named}` of `{}` as {walked} where `{mark}` makes it {asked}",
                        class.name, body.name
                    ));
                }
            }
        }
        let mut calls = Vec::new();
        super::carried::gather_calls_in_statements(
            &body.algorithm,
            registry,
            &body.name,
            &body.imports,
            &mut calls,
        );
        for written in bindings {
            super::carried::gather_calls(written, registry, &body.name, &body.imports, &mut calls);
        }
        // A copy calls a callee under the pair where the callee is a
        // copy too, and such a callee reads the medium itself. A body
        // called under the name that wrote it calls every callee so.
        wanted.extend(calls.into_iter().map(|called| {
            let paired = carried_itself
                && registry.get(called.as_str()).is_some_and(|callee| {
                    super::carried::paired_under(callee, registry, mark).is_some()
                });
            (called, paired)
        }));
    }
    None
}

/// Every expression a run of statements holds, conditions and
/// subscripts included.
fn statement_exprs<'a>(body: &'a [Statement], out: &mut Vec<&'a Expr>) {
    for statement in body {
        match statement {
            Statement::Assign(_, subscripts, value) => {
                out.extend(subscripts);
                out.push(value);
            }
            Statement::TupleAssign(_, value) => out.push(value),
            Statement::Assert(condition, _) => out.push(condition),
            Statement::Call(_, args) => out.extend(args),
            Statement::If(branches) | Statement::When(branches) => {
                for branch in branches {
                    out.extend(&branch.condition);
                    statement_exprs(&branch.body, out);
                }
            }
            Statement::For(_, range, inner) => {
                out.extend(range);
                statement_exprs(inner, out);
            }
            Statement::While(condition, inner) => {
                out.push(condition);
                statement_exprs(inner, out);
            }
            Statement::Break | Statement::Return => {}
        }
    }
}

/// Whether a body that reads nothing of its medium but a record the
/// medium writes out whole - the gas data of an ideal gas mixture - is
/// carried under the medium. `OXIDELICA_NO_MEDIUM_RECORDS_READ` keeps
/// the old reading, in which only numbers and lists of them counted, so
/// that one binary gives both halves of a measurement.
fn records_read_as_settled() -> bool {
    std::env::var_os("OXIDELICA_NO_MEDIUM_RECORDS_READ").is_none()
}

/// The truth of a condition that needs no value from the model: a
/// literal, or a comparison of two numbers. Anything that still names
/// something is not settled, and the operator keeps both its sides.
fn settled_truth(expr: &Expr) -> Option<bool> {
    match expr {
        Expr::Bool(b) => Some(*b),
        Expr::Not(inner) => settled_truth(inner).map(|b| !b),
        Expr::Rel(op, l, r) => match (l.as_ref(), r.as_ref()) {
            (Expr::Number(a), Expr::Number(b)) => Some(match op {
                RelOp::Lt => a < b,
                RelOp::Le => a <= b,
                RelOp::Gt => a > b,
                RelOp::Ge => a >= b,
                RelOp::Eq => a == b,
                RelOp::Ne => a != b,
            }),
            _ => None,
        },
        _ => None,
    }
}

/// The whole shape of an argument that expanded to no elements, from
/// what wrote it: the lengths of a `fill`, `zeros` or `ones` given in
/// place, or the declared lengths of a name. `None` where neither says
/// more than one axis, so the expansion's own `[0]` stands.
pub(super) fn empty_shape_stated(arg: &Expr, shapes: &Shapes) -> Option<Vec<i64>> {
    let whole: Vec<i64> = match arg {
        Expr::Call(name, args) if matches!(name.as_str(), "fill" | "zeros" | "ones") => {
            let axes = if name == "fill" {
                args.len().checked_sub(1)?
            } else {
                args.len()
            };
            (0..axes)
                .map(|axis| super::constants::array_length(arg, axis))
                .collect::<Option<_>>()?
        }
        Expr::Ref(name) => shapes.sizes.get(name.as_str())?.clone(),
        _ => return None,
    };
    (whole.len() > 1 && whole.first() == Some(&0)).then_some(whole)
}

/// The arguments of a record's constructor by the names of its fields,
/// where fewer are given than the record has: `C(6)` of `record C Real
/// x; Real w = 4; end C;` (12.6). A `final` field is no input of the
/// constructor, and one left out has to declare a value for itself.
/// Nothing where that is not the case, or where every field is given.
/// `OXIDELICA_CONSTRUCTORS_TAKE_ALL=1` gives the old reading back.
fn first_fields(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    args: &[Expr],
) -> Option<Vec<Expr>> {
    static ALL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let fields = super::record_fields::record_components(registry, class, 0);
    if args.is_empty()
        || args.len() >= fields.len()
        || *ALL.get_or_init(|| std::env::var_os("OXIDELICA_CONSTRUCTORS_TAKE_ALL").is_some())
    {
        return None;
    }
    let inputs: Vec<_> = fields.iter().filter(|field| !field.is_final).collect();
    let left_out = inputs.get(args.len()..)?;
    left_out
        .iter()
        .all(|field| field.binding.is_some())
        .then(|| {
            inputs
                .iter()
                .zip(args)
                .map(|(field, arg)| {
                    Expr::NamedArg(field.name.clone(), std::sync::Arc::new(arg.clone()))
                })
                .collect()
        })
}

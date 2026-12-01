//! Shapes: how long each array of a class is, measured before
//! anything is expanded.
//!
//! The expansion in `arrays.rs` reads these tables and never builds
//! them; they are gathered here, from declarations and from what a
//! caller handed in.

use super::*;
use std::cell::OnceCell;

/// Dimensions of every array component of a class and of its bases.
pub(super) fn collect_shapes(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    consts: &HashMap<String, f64>,
    given: &HashMap<String, f64>,
    out: &mut HashMap<String, Vec<i64>>,
    depth: usize,
) {
    collect_shapes_under(registry, class, "", consts, given, &[], out, depth)
}

/// The same, told what the class was handed.
///
/// A flexible `:` length is read from the value a component is given,
/// and a value handed down beats the one the declaration wrote: a
/// table block declares `table[:] = {0, 1}` and is handed
/// `{2, 4, 6, 8}`, so its length is four rather than two. Measuring
/// the declaration would put a number in the table that the model has
/// already overruled, and a wrong number there is worse than none: a
/// parameter settled from it is settled for good, while a name with no
/// shape is simply asked again later.
pub(super) fn collect_shapes_given(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    consts: &HashMap<String, f64>,
    given: &HashMap<String, f64>,
    handed: &[(String, Expr)],
    out: &mut HashMap<String, Vec<i64>>,
    depth: usize,
) {
    collect_shapes_under(registry, class, "", consts, given, handed, out, depth)
}

/// The shapes of the members a handed-down value actually names.
///
/// A modifier handed down an `extends` may name a member of a sibling
/// component rather than a declaration of the class handing it: an
/// induction machine writes `extends PartialBasicMachine(final idq_rs
/// = airGap.i_rs)`, where `airGap` stands beside the `extends` and is
/// no declaration of the base at all. Measured only through records,
/// that member had no shape, so the value came back whole and every
/// element of the bound array was tied to the whole array - one
/// equation per pair where one per element was owed.
///
/// Only the names the modifiers write are looked up. Walking into
/// every component of every class to measure members nobody asks
/// about cost nine models and seven times the flattening, since a
/// shape measured under the wrong constants is worse than no shape
/// at all.
pub(super) fn collect_member_shapes_named(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    consts: &HashMap<String, f64>,
    handed: &[(String, Expr)],
    out: &mut HashMap<String, Vec<i64>>,
) {
    // What the values name, dotted, with the head and the tail apart.
    // A value naming a member is a name and nothing else: `final
    // idq_rs = airGap.i_rs` is the whole of it. A name buried in
    // arithmetic is not looked for, since a shape is wanted only
    // where the value comes back whole and is spread over elements,
    // and that is the bare name.
    let mut wanted: Vec<(String, String)> = Vec::new();
    for (_, value) in handed {
        let Expr::Ref(name) = value else {
            continue;
        };
        {
            let Some((head, tail)) = name.split_once('.') else {
                continue;
            };
            // Only a plain member, not a path through several
            // components: a deeper name is a guess about which class
            // each step lands in, and this compiler owes a refusal
            // rather than a guess.
            if tail.contains('.') || out.contains_key(name.as_str()) {
                continue;
            }
            wanted.push((head.to_string(), tail.to_string()));
        }
    }
    if wanted.is_empty() {
        return;
    }
    let scope = class.name.as_str();
    for component in &class.components {
        // An array of components has no one shape to read a member
        // off, so it is left unmeasured rather than guessed at.
        if !component.dimensions.is_empty() {
            continue;
        }
        if !wanted.iter().any(|(head, _)| head == &component.name) {
            continue;
        }
        let Some(of) = lookup(registry, &component.type_name, scope, &class.imports) else {
            continue;
        };
        if !matches!(of.kind, ClassKind::Model | ClassKind::Block) {
            continue;
        }
        let mut below = HashMap::new();
        collect_shapes_under(
            registry,
            of,
            "",
            consts,
            &HashMap::new(),
            &[],
            &mut below,
            0,
        );
        for (head, tail) in &wanted {
            if head != &component.name {
                continue;
            }
            if let Some(shape) = below.get(tail.as_str()) {
                out.entry(format!("{head}.{tail}"))
                    .or_insert_with(|| shape.clone());
            }
        }
    }
}

/// What a record declaration hands its record, and what the record's
/// `extends` hand its bases, as one list a base reads its lengths from.
/// The declaration speaks last and so first: a name it sets is not
/// taken again from an `extends` below it, which keeps the list free
/// of a name twice, so that reading it by the first entry or by the
/// last says the same.
fn handed_to_a_record(
    registry: &HashMap<&str, &ClassDef>,
    record: &ClassDef,
    written: &[(String, Expr)],
) -> Vec<(String, Expr)> {
    let mut out: Vec<(String, Expr)> = written.to_vec();
    let mut level = vec![record];
    let mut depth = 0;
    while let Some(class) = level.pop() {
        depth += 1;
        if depth > MAX_DEPTH {
            break;
        }
        for extend in &class.extends {
            for (name, value) in &extend.modifiers {
                if !out.iter().any(|(held, _)| held == name) {
                    out.push((name.clone(), value.clone()));
                }
            }
            if let Some(base) = lookup(registry, &extend.base, &class.name, &class.imports) {
                level.push(base);
            }
        }
    }
    out
}

/// Whether a record's fields are measured off the record's own
/// declarations alone, as they were before:
/// `OXIDELICA_RECORD_SHAPES_AS_DECLARED`, so that one binary gives both
/// halves of a measurement.
fn record_shapes_as_declared() -> bool {
    std::env::var_os("OXIDELICA_RECORD_SHAPES_AS_DECLARED").is_some()
}

/// The same, for the members of a record below a name.
#[expect(clippy::too_many_arguments)]
fn collect_shapes_under(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    consts: &HashMap<String, f64>,
    given: &HashMap<String, f64>,
    handed: &[(String, Expr)],
    out: &mut HashMap<String, Vec<i64>>,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let scope = class.name.as_str();
    // The whole numbers this class settles for itself, worked out only
    // where a dimension goes unmeasured otherwise. A length is usually
    // a name of the class carrying it - `parameter SI.Length[n]
    // lengths` beside the `extends` that sets `n` - and the visit
    // below reaches declarations in source order, base first, so a
    // length standing above the number it names is measured against
    // nothing. That is what left a pipe's `dxs` shapeless: `n` is set
    // by the very `extends` carrying the modifier.
    //
    // Behind a cell rather than worked out outright, because every
    // class of the library passes through here and nearly all of them
    // measure fine off what they were handed. A test that costs
    // nothing goes first.
    let declared: OnceCell<HashMap<String, f64>> = OnceCell::new();
    for extend in &class.extends {
        // `redeclare function extends density_derX` names the class it
        // replaces, and asked by that name from where it stands it
        // finds itself, which has no output declared. The base is the
        // one it replaces, as `function_components` already reads it:
        // looked up here the plain way, `Density[nX] dddX` was never
        // measured, and the moist air's `dddX[Water] := ...` element by
        // element came back as an output never assigned.
        let base = match extend.from_base && std::env::var_os("OXIDELICA_NO_BASE_SHAPES").is_none()
        {
            true => super::inheritance::inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, scope, &class.imports),
        };
        if let Some(base) = base {
            collect_shapes_under(
                registry,
                base,
                prefix,
                consts,
                given,
                handed,
                out,
                depth + 1,
            );
        }
    }
    for component in &class.components {
        // A type may be an array of its own - `type Axis = Real[3]` -
        // and then the declaration is that shape whether or not it
        // wrote any dimensions itself.
        let mut component = component.clone();
        resolve_type(registry, &mut component, scope, &class.imports);
        let component = &component;
        // A record's members are shaped too, and a body handed one -
        // `input Orientation R` - reads `R.T` off it.
        if let Some(of) = lookup(registry, &component.type_name, scope, &class.imports)
            .filter(|of| of.kind == ClassKind::Record)
        {
            let below = format!("{prefix}{}.", component.name);
            // Measured with what the declaration handed the record and
            // what the record's own `extends` handed its base. A record
            // is measured here and nowhere else, before anything is
            // instantiated, so a length read off the defaults is the
            // length for good: `parameter CD cd(n = 2, x = {0.2, 0.1})`
            // over `Real x[n]` with `n = 1` was measured one long, a
            // `sum(x)` handed up an `extends` came to `x[1]` alone, and
            // a battery cell's resistance came out as its total less
            // the first of its two RC elements - a wrong number, given
            // without a word. A model is not walked this way, which is
            // why the same declarations in a `model` were right.
            let handed_down = match record_shapes_as_declared() {
                true => Vec::new(),
                false => handed_to_a_record(registry, of, &component.modifiers),
            };
            collect_shapes_under(
                registry,
                of,
                &below,
                consts,
                given,
                &handed_down,
                out,
                depth + 1,
            );
        }
        if component.dimensions.is_empty() {
            continue;
        }
        // A flexible length already measured is what the caller
        // handed in, and it outranks the declaration's default:
        // `input Real B[n, :] = fill(0.0, n, 0)` handed two columns
        // has two, and reading the default instead gave an output
        // sized `size(B, 2)` no elements and two values to take.
        let key = format!("{prefix}{}", component.name);
        if out.contains_key(&key)
            && component
                .dimensions
                .iter()
                .any(|d| matches!(d, Expr::ColonSubscript))
            && std::env::var_os("OXIDELICA_DEFAULT_SHAPES_WIN").is_none()
        {
            continue;
        }
        // Declarations are visited in source order, so a length
        // written as `size(v, 1)` can look up a `v` already measured -
        // which is how a function's result takes the shape of its
        // argument. A type dimension (`Boolean`, an enumeration) or a
        // flexible `:` read from the declaration's value is measured
        // the same way it is when the component is instantiated.
        let sizes: Option<Vec<i64>> = component
            .dimensions
            .iter()
            .enumerate()
            .map(|(axis, dimension)| {
                // A length may be a constant of the class around the
                // declaration, named plainly: a random generator says
                // `output Integer state[nState]` and `nState` is a
                // constant of the package holding the function. The
                // table of constants knows it by its full name, so the
                // declaration is read the way its writer meant it
                // before it is measured.
                let _settling = super::constants::SettlingParameter::now();
                let named = super::constants::substitute_class_constants(
                    dimension,
                    registry,
                    scope,
                    &class.imports,
                    &[],
                );
                let dimension = &named;
                match dimension {
                    Expr::Ref(name) if name == "Boolean" => Some(2),
                    // A length the call decided: `output Integer[nState]
                    // state` of a function whose `nState` is an input. The
                    // caller's number is what says how long it is, and it
                    // is only ever a handful of names, so it is asked
                    // first and costs nothing.
                    _ if !given.is_empty() && const_eval(dimension, given).is_some() => {
                        const_eval(dimension, given).map(|length| length as i64)
                    }
                    Expr::Ref(name) => lookup(registry, name, scope, &class.imports)
                        .filter(|c| !c.enumeration.is_empty())
                        .map(|c| c.enumeration.len() as i64)
                        .or_else(|| dimension_value(dimension, consts, out))
                        // Last, and only where every cheaper reading
                        // came back with nothing: the number this
                        // class settles for the name itself.
                        .or_else(|| {
                            let numbers = declared.get_or_init(|| {
                                settled_numbers(registry, class, consts, handed, 0)
                            });
                            dimension_value(dimension, numbers, out)
                        }),
                    Expr::ColonSubscript => {
                        // What the model handed this component beats
                        // what its declaration wrote: the declaration
                        // is the default, and the default was
                        // overruled. Where the handed value cannot be
                        // measured, nothing is written rather than the
                        // losing number - a name with no shape is
                        // asked again, a wrong shape is settled for
                        // good.
                        let value = handed
                            .iter()
                            .find(|(name, _)| name == &component.name)
                            .map(|(_, given)| given)
                            .or(component.binding.as_ref());
                        value.and_then(|binding| {
                            // A table told where to find its numbers
                            // knows how wide it is only once the file
                            // is read, and the file is named among
                            // the same values that were handed down.
                            let handed_text = |wanted: &str| {
                                handed.iter().find_map(|(name, given)| match given {
                                    Expr::Str(text) if name == wanted => Some(text.clone()),
                                    _ => None,
                                })
                            };
                            let handed_truth = |wanted: &str| {
                                handed.iter().find_map(|(name, given)| match given {
                                    Expr::Bool(yes) if name == wanted => Some(*yes),
                                    _ => None,
                                })
                            };
                            let handed_count = |wanted: &str| {
                                handed.iter().find_map(|(name, given)| match given {
                                    Expr::Number(count) if name == wanted => Some(*count),
                                    _ => None,
                                })
                            };
                            if let Some(length) = super::extents::size_of_a_table_in_a_file(
                                binding,
                                axis,
                                handed_text,
                                handed_truth,
                                handed_count,
                            ) {
                                return Some(length);
                            }
                            // A value written out says its length outright.
                            if let Some(length) =
                                flexible_size(binding, axis, registry, scope, &class.imports)
                            {
                                return Some(length);
                            }
                            // A range says it by its bounds: the table
                            // blocks write `columns[:] = 2:size(table, 2)`,
                            // and how many columns that is depends on the
                            // table. The bounds are read against the
                            // numbers in view and the arrays measured so
                            // far, both of which are here.
                            if let Some(length) = range_length(binding, axis, consts, out) {
                                return Some(length);
                            }
                            // A value that is neither written out nor a
                            // range still has a length once it is built:
                            // a table block is handed `table = {{...}
                            // for j in 1:size(Ptable, 1)}`, a
                            // comprehension whose count nothing here
                            // reads outright. Building it says how long
                            // it is, and the length is what the
                            // declarations after it are written against
                            // - `columns[:] = 2:size(table, 2)`, and
                            // `nout = size(columns, 1)` behind that.
                            //
                            // Asked last, after every cheaper reading
                            // has failed, because building a value is
                            // dearer than measuring one. On failure
                            // nothing is written: a wrong number here is
                            // settled for good, where a missing one is
                            // asked again later.
                            let no_loop_vars = HashMap::new();
                            let shapes = Shapes {
                                sizes: out,
                                loop_vars: &no_loop_vars,
                                consts,
                                records: super::arrays::no_records(),
                            };
                            let mark = super::algorithms::checks_mark();
                            let built = super::arrays::expand(
                                binding,
                                &shapes,
                                registry,
                                scope,
                                &class.imports,
                                0,
                            );
                            super::algorithms::checks_rewind(mark);
                            built.ok()?.shape().get(axis).map(|length| *length as i64)
                        })
                    }
                    _ => dimension_value(dimension, consts, out),
                }
            })
            .collect();
        if let Some(sizes) = sizes {
            out.insert(format!("{prefix}{}", component.name), sizes);
        }
    }
}

/// The whole numbers a class settles for its own scalar names.
///
/// A dimension is usually a name of the class carrying it, and what
/// gives that name its value may stand anywhere: in a base visited
/// later, or on the `extends` that reaches the base. A pipe declares
/// `Real[n] dxs` and says `extends PartialTwoPortFlow(final n =
/// nNodes)` below it, so `n` cannot be read from the declarations in
/// the order they are written.
///
/// What the model handed in outranks everything: `nNodes` is the
/// pipe's own default of two until a site writes `nNodes = 1`, and
/// measuring `dxs` at two there would be a wrong shape settled for
/// good - worse than none, since a name with no shape is asked again
/// later. So the handed values are read first and are never overruled
/// by a declaration. Anything that does not settle to a whole number
/// is left out rather than guessed at.
fn settled_numbers(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    consts: &HashMap<String, f64>,
    handed: &[(String, Expr)],
    depth: usize,
) -> HashMap<String, f64> {
    let mut out = HashMap::new();
    if depth > MAX_DEPTH {
        return out;
    }
    // The bases' defaults first, so that a class extending them may
    // overrule what they say.
    for extend in &class.extends {
        if let Some(base) = lookup(registry, &extend.base, &class.name, &class.imports) {
            // The handed values travel down with the walk. What the
            // model wrote is about the whole instance, bases and all:
            // a site writing `nNodes = 1` on a pipe is answering a
            // name the pipe's base declares, and a base measured
            // without it settles the default of two - a wrong shape,
            // and a wrong shape is settled for good.
            out.extend(settled_numbers(registry, base, consts, handed, depth + 1));
        }
    }
    // Then this class's own declarations.
    for component in &class.components {
        if !component.dimensions.is_empty() || component.variability == Variability::Continuous {
            continue;
        }
        if let Some(binding) = &component.binding {
            if let Some(number) = whole_number(binding, consts, &out) {
                out.insert(component.name.clone(), number);
            }
        }
    }
    // Then what its `extends` say, which are written against the names
    // just gathered: `final n = nNodes` answers with a name of this
    // class.
    for extend in &class.extends {
        for (name, value) in &extend.modifiers {
            if let Some(number) = whole_number(value, consts, &out) {
                out.insert(name.clone(), number);
            }
        }
    }
    // And last what the model handed in, which overrules all of it -
    // written into the names the `extends` answer with as well as its
    // own, since a modifier setting `nNodes` is what `n` was defined
    // from.
    for (name, value) in handed {
        if let Some(number) = whole_number(value, consts, &out) {
            out.insert(name.clone(), number);
        }
    }
    for extend in &class.extends {
        for (name, value) in &extend.modifiers {
            if let Some(number) = whole_number(value, consts, &out) {
                out.insert(name.clone(), number);
            }
        }
    }
    out
}

/// A value that settles to a whole number against the numbers in view,
/// and nothing else.
fn whole_number(
    value: &Expr,
    consts: &HashMap<String, f64>,
    so_far: &HashMap<String, f64>,
) -> Option<f64> {
    let mut both = so_far.clone();
    both.extend(consts.iter().map(|(name, held)| (name.clone(), *held)));
    let number = const_eval(value, &both)?;
    (number.fract() == 0.0).then_some(number)
}

/// How long a range comes to, for a flexible `:` size read from one.
///
/// `2:size(table, 2)` is how the table blocks say which columns they
/// take, and the length is the count of steps from one bound to the
/// other. The bounds may themselves ask after an array already
/// measured, so both tables are read. Nothing that cannot be settled
/// here is guessed at: an unmeasurable range comes back unmeasured.
pub(super) fn range_length(
    binding: &Expr,
    axis: usize,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
) -> Option<i64> {
    if axis != 0 {
        return None;
    }
    let Expr::Range(from, step, to) = binding else {
        return None;
    };
    let settle = |e: &Expr| {
        const_eval(e, consts).or_else(|| dimension_value(e, consts, sizes).map(|n| n as f64))
    };
    let (from, to) = (settle(from)?, settle(to)?);
    let step = match step {
        None => 1.0,
        Some(step) => settle(step)?,
    };
    if step == 0.0 {
        return None;
    }
    let count = ((to - from) / step).floor() + 1.0;
    (count.is_finite() && count >= 0.0).then_some(count as i64)
}

/// An array of the given shape, every element the same.
pub(super) fn nested(lengths: &[i64], value: &Expr) -> Value {
    nested_value(lengths, &Value::Scalar(value.clone()))
}

/// The same, where what is repeated is a whole value: `fill(Complex(0),
/// m)` fills with a record, and a record is its fields.
pub(super) fn nested_value(lengths: &[i64], value: &Value) -> Value {
    match lengths.split_first() {
        None => value.clone(),
        Some((&length, rest)) => {
            Value::Array((0..length).map(|_| nested_value(rest, value)).collect())
        }
    }
}

/// The shape of a value, as the dimension tables spell it.
pub(super) fn shape_i64(value: &Value) -> Vec<i64> {
    value
        .shape()
        .into_iter()
        .map(|length| length as i64)
        .collect()
}

/// What an expression comes to where the lengths of things are part
/// of the answer: `size(u, 1) > 0` is a condition an `if` equation
/// may be written on, and by the time equations are read the shapes
/// are settled.
///
/// Arithmetic and comparison over lengths and numbers, and nothing
/// else - a condition that reads a variable is one the run decides,
/// and this must not pretend otherwise.
pub(super) fn settled_by_shape(
    expr: &Expr,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
) -> Option<f64> {
    if let Some(length) = dimension_value(expr, consts, sizes) {
        return Some(length as f64);
    }
    let recur = |inner: &Expr| settled_by_shape(inner, consts, sizes);
    match expr {
        Expr::Number(value) => Some(*value),
        Expr::Bool(value) => Some(*value as i64 as f64),
        Expr::Neg(inner) => recur(inner).map(|value| -value),
        Expr::Bin(op, a, b) => {
            let (a, b) = (recur(a)?, recur(b)?);
            Some(match op {
                BinOp::Add => a + b,
                BinOp::Sub => a - b,
                BinOp::Mul => a * b,
                BinOp::Div => a / b,
                BinOp::Pow => a.powf(b),
            })
        }
        Expr::Rel(op, a, b) => {
            let (a, b) = (recur(a)?, recur(b)?);
            let held = match op {
                RelOp::Lt => a < b,
                RelOp::Le => a <= b,
                RelOp::Gt => a > b,
                RelOp::Ge => a >= b,
                RelOp::Eq => a == b,
                RelOp::Ne => a != b,
            };
            Some(held as i64 as f64)
        }
        Expr::And(a, b) => Some(((recur(a)? != 0.0) && (recur(b)? != 0.0)) as i64 as f64),
        Expr::Or(a, b) => Some(((recur(a)? != 0.0) || (recur(b)? != 0.0)) as i64 as f64),
        Expr::Not(inner) => Some((recur(inner)? == 0.0) as i64 as f64),
        // An `if` inside a condition: settled where all three parts
        // are, which the exhaustiveness check is what found - it was
        // being dropped silently before.
        Expr::If(condition, then, otherwise) => {
            if recur(condition)? != 0.0 {
                recur(then)
            } else {
                recur(otherwise)
            }
        }
        // A name is a value the run carries, not a length: whatever
        // `dimension_value` could tell about one it has told already.
        Expr::Ref(_) | Expr::Member(..) | Expr::Index(..) => None,
        // A call that is not a question about shape is a question for
        // the run - `size` and `ndims` were answered above.
        Expr::Call(..) => None,
        // Arrays, ranges and the rest are not numbers, and a condition
        // an `if` equation stands on has to come to one.
        Expr::Array(_)
        | Expr::MatrixRows(_)
        | Expr::Range(..)
        | Expr::Comprehension(..)
        | Expr::Tuple(_)
        | Expr::NamedArg(..)
        | Expr::Str(_)
        | Expr::Elementwise(..)
        | Expr::WithDerivative(..) => None,
        // Time moves, and a subscript standing alone is part of an
        // index rather than a value.
        Expr::Time | Expr::ColonSubscript | Expr::EndSubscript => None,
    }
}

/// One array dimension as a number, or `None` when it cannot be told
/// here - a colon waiting for a call site, or a length that depends on
/// something not yet known.
pub(super) fn dimension_value(
    expr: &Expr,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
) -> Option<i64> {
    // `size(v)` and `size(v, k)` of something already measured.
    if let Expr::Call(name, args) = expr {
        if name == "size" && !args.is_empty() {
            if let Expr::Ref(of) = &args[0] {
                let shape = sizes.get(of)?;
                let index = match args.get(1) {
                    None => 0,
                    Some(dimension) => const_eval(dimension, consts)? as usize - 1,
                };
                return shape.get(index).copied();
            }
        }
    }
    // And `size(a, 1) - 1` is a length too: a transfer function is
    // one state shorter than its denominator has coefficients, and
    // the library writes exactly that. The measured sizes are not in
    // the constants, so a `size` standing anywhere inside an
    // expression is answered first and the arithmetic done after.
    let answered = measured_sizes(expr, consts, sizes);
    let value = const_eval(&answered, consts)?;
    (value.fract() == 0.0 && value >= 0.0).then_some(value as i64)
}

/// Every `size(...)` of an already measured name, replaced by what it
/// measures.
fn measured_sizes(
    expr: &Expr,
    consts: &HashMap<String, f64>,
    sizes: &HashMap<String, Vec<i64>>,
) -> Expr {
    if let Expr::Call(name, args) = expr {
        if name == "size" && !args.is_empty() {
            if let Expr::Ref(of) = &args[0] {
                let held = sizes.get(of).and_then(|shape| {
                    let index = match args.get(1) {
                        None => Some(0),
                        Some(dimension) => {
                            const_eval(dimension, consts).map(|held| held as usize - 1)
                        }
                    }?;
                    shape.get(index).copied()
                });
                if let Some(length) = held {
                    return Expr::Number(length as f64);
                }
            }
        }
    }
    expr.map_children(&mut |held| measured_sizes(held, consts, sizes))
}

/// The same shapes under the instance path, since equations are
/// prefixed before they are expanded.
pub(super) fn prefixed_sizes(
    sizes: &HashMap<String, Vec<i64>>,
    prefix: &str,
) -> HashMap<String, Vec<i64>> {
    sizes
        .iter()
        .map(|(name, dimensions)| (format!("{prefix}{name}"), dimensions.clone()))
        .collect()
}

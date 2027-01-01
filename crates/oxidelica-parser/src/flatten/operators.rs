//! Operators a record declares for itself.

use super::shapes::*;
use super::*;

/// How an operator is spelled where a record declares it.
pub(super) fn operator_symbol(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Pow => "^",
    }
}

/// How a relational operator is spelled where a record declares one.
pub(super) fn relation_symbol(op: RelOp) -> &'static str {
    match op {
        RelOp::Lt => "<",
        RelOp::Le => "<=",
        RelOp::Gt => ">",
        RelOp::Ge => ">=",
        RelOp::Eq => "==",
        RelOp::Ne => "<>",
    }
}

/// Work an overloaded operator, or say why the record cannot.
#[expect(clippy::too_many_arguments)]
pub(super) fn apply_operator(
    record: &str,
    symbol: &str,
    args: &[Expr],
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    depth: usize,
) -> Result<Value, String> {
    let Some(function) = operator_function(registry, record, symbol, args.len()) else {
        return Err(format!(
            "`{record}` has no operator `{symbol}` taking {} argument(s)",
            args.len()
        ));
    };
    let recur = |e: &Expr| expand(e, shapes, registry, scope, imports, depth + 1);
    let mut values = args
        .iter()
        .map(&recur)
        .collect::<Result<Vec<_>, String>>()?;
    // A number standing where the operator wants a record is that
    // record built from it: `N*i` of a `Complex` and a `Real` is the
    // multiplication of two complex numbers, the second of them with
    // no imaginary part. The library writes it that way and declares
    // no operator for the mixture, because the language says a value
    // is converted by the record's own constructor where one applies.
    let inputs: Vec<Component> = inlining::function_components(registry, function, 0)
        .into_iter()
        .filter(|c| c.causality == Causality::Input)
        .collect();
    for ((input, value), written) in inputs.iter().zip(&mut values).zip(args) {
        let wants_record = input.dimensions.is_empty()
            && record_fields::record_input_fields(registry, function, input)
                .is_some_and(|f| f.len() > 1);
        // One of an array of records is a single name - `v[2]` - and a
        // single name looks exactly like a number here. Converted as
        // if it were one, `Complex(v[2])` built a record whose real
        // part is a whole record, and the operator was handed a pair
        // of pairs where one pair was meant. What tells them apart is
        // not the shape but the expression: what is already a record
        // of this class needs no constructor.
        let already_a_record = record_class_of(written, shapes, registry, scope, imports).is_some();
        if wants_record && !already_a_record && matches!(value, Value::Scalar(_)) {
            let number = value.clone().into_expr();
            *value = expand(
                &Expr::Call(input.type_name.clone(), vec![number]),
                shapes,
                registry,
                &function.name,
                &function.imports,
                depth + 1,
            )?;
        }
    }
    // Two vectors multiplied are their scalar product, not a
    // multiplication apiece. `y = k*u` of two `Complex[3]` is one
    // complex number - the way `Real[3]` times `Real[3]` is one real -
    // and it is how the complex blocks write a sum: `Sum` of the
    // complex library multiplies its gains by its inputs and answers
    // with a single value. Vectorized instead it answered with three,
    // and an equation between one record and three was refused.
    //
    // Only for `*`, only where both sides are arrays of the record,
    // and only where the record can add: the product of the pairs is
    // summed with the record's own `+`, which is what the language
    // means by a scalar product over anything but numbers.
    if symbol == "*" && values.len() == 2 {
        let lengths: Vec<Option<usize>> = values
            .iter()
            .map(|value| match value {
                Value::Array(items) => Some(items.len()),
                Value::Scalar(_) => None,
            })
            .collect();
        if let (Some(left), Some(right)) = (lengths[0], lengths[1]) {
            // A vector of records, not a record of fields: the fields
            // of one are what the operator's own body reads, and it
            // is the elements that pair off here.
            let of_records = values.iter().all(|value| {
                spread_of_records(function, registry, shapes, std::slice::from_ref(value)).is_some()
            });
            // Two vectors are what is summed here. A matrix of records
            // is a row of such sums and not one of them, and summed as
            // one it answered with a wrong number.
            if of_records
                && values
                    .iter()
                    .any(|value| rows_of_records(value, function, shapes, registry))
            {
                return Err(format!(
                    "`*` of `{record}` with a matrix of them on one side is not worked out yet"
                ));
            }
            if of_records && operator_function(registry, record, "+", 2).is_some() {
                if left != right {
                    return Err(format!(
                        "a scalar product of `{record}` needs equal lengths, got {left} and {right}"
                    ));
                }
                let pairs = Spread {
                    times: left,
                    taken_apart: vec![true; values.len()],
                };
                let mut total: Option<Value> = None;
                for index in 0..left {
                    let each = one_of_each(&values, &pairs, index, shapes, registry, &recur)?;
                    let product = apply_operator(
                        record,
                        symbol,
                        &each,
                        shapes,
                        registry,
                        scope,
                        imports,
                        depth + 1,
                    )?;
                    total = Some(match total {
                        None => product,
                        Some(so_far) => apply_operator(
                            record,
                            "+",
                            &[so_far.into_expr(), product.into_expr()],
                            shapes,
                            registry,
                            scope,
                            imports,
                            depth + 1,
                        )?,
                    });
                }
                if let Some(total) = total {
                    return Ok(total);
                }
            }
        }
    }
    // An operator written for one record and handed a whole array of
    // them works on each in turn: `v1 - v2` of two `Complex[3]` is
    // three subtractions. The language vectorizes a function this way
    // and an operator is one.
    if let Some(spread) = spread_of_records(function, registry, shapes, &values) {
        let elements = (0..spread.times)
            .map(|index| {
                let each = one_of_each(&values, &spread, index, shapes, registry, &recur)?;
                apply_operator(
                    record,
                    symbol,
                    &each,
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
    let argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
    let arguments: Vec<Expr> = values.into_iter().map(Value::into_expr).collect();
    let result = inlining::inline_function_outputs(
        function,
        &arguments,
        &argument_shapes,
        shapes.consts,
        registry,
        depth + 1,
    )
    .or_else(|why| inlining::outputs_of_the_road_taken(why, function, &arguments, registry, scope))?
    .remove(0)
    .1;
    expand(&result, shapes, registry, scope, imports, depth + 1)
}

/// The record class an expression is of, when it is of one.
///
/// An overloaded operator is chosen by the record its operands belong
/// to, and that has to be known before the operands are expanded -
/// once they are, a record and an array of the same length look alike.
pub(super) fn record_class_of(
    expr: &Expr,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    let recur = |e: &Expr| record_class_of(e, shapes, registry, scope, imports);
    match expr {
        Expr::Ref(name) => shapes.records.get(name).cloned().or_else(|| {
            // A name that has already been flattened carries its
            // subscripts: the caller's `vs[1]` is what a body reads
            // where it wrote `v[k]`, and the table files the
            // declaration under `vs`, written once however many of it
            // there are. So the subscripts come off from the right and
            // the first name the table knows is the one - the same
            // reading `whole_record` does on the other side of the
            // call. Without it the element of an array of records read
            // as a plain number, its own operator was never reached,
            // and a subtraction of two phasors came back as arithmetic
            // on two names nothing declares.
            // Only where the subscript is the last thing on the name:
            // `vs[1]` is one of an array of records, and `vs[1].re` is
            // a field of one - a number, whatever its record is. Read
            // the second as a record too and its fields are written
            // out a second time, which is how `vs[1].re.re` came to be
            // asked for.
            if !name.ends_with(']') {
                return None;
            }
            let mut shortened = name.clone();
            while let Some(open) = shortened.rfind('[') {
                let close = shortened[open..].find(']')?;
                shortened = format!("{}{}", &shortened[..open], &shortened[open + close + 1..]);
                if let Some(of) = shapes.records.get(&shortened) {
                    return Some(of.clone());
                }
            }
            None
        }),
        // One of an array of records is a record: `v[2]` of a
        // `Complex[3]` is a `Complex`, and it arrives here as a
        // subscript on the array whose type the table does hold.
        // Unread, the operator the record declares was never reached
        // and the multiplication of two phasors fell back on
        // arithmetic.
        Expr::Index(base, _) => recur(base),
        // An array written out is an array of whatever its items are:
        // `{FluidConstants(molarMass = ..., ...)}` is how a medium
        // declares its constants, and one of them subscripted is that
        // record.
        Expr::Array(items) => items.first().and_then(recur),
        // An operator returns the record it was found on; the operands
        // of a mixed expression need only one of them to say which.
        Expr::Bin(_, l, r) | Expr::Elementwise(_, l, r) => recur(l).or_else(|| recur(r)),
        Expr::Neg(inner) => recur(inner),
        Expr::If(_, then, otherwise) => recur(then).or_else(|| recur(otherwise)),
        // `Complex(1, 2)` builds one.
        Expr::Call(name, _) => {
            let called = lookup(registry, name, scope, imports)?;
            if called.kind == ClassKind::Record {
                return Some(called.name.clone());
            }
            // And a function whose one output is a record answers
            // with one: `sin(a) / cos(a)` of the complex library is
            // a division of two complex numbers. Read as anything
            // else, the two results reached the array layer as two
            // lists of two and were refused as an array divisor,
            // where the same formula over two named records went
            // through the record's own `'/'`.
            if called.kind != ClassKind::Function || function_records_off() {
                return None;
            }
            function_record_remembered(registry, called)
        }
        _ => None,
    }
}

thread_local! {
    /// The record a function answers with, by the function's full name,
    /// for as long as one registry stands - the answer and the refusal
    /// alike, since nearly every function asked about answers with a
    /// number. Keyed by a class of the registry, so it is bounded by the
    /// registry; cleared by `StandingNames` on both sides.
    pub(super) static FUNCTION_RECORDS: std::cell::RefCell<HashMap<String, Option<String>>> =
        std::cell::RefCell::new(HashMap::new());
}

/// The record a function answers with, worked out once per function
/// while the registry stands still. The answer depends on nothing but
/// the function and the registry: its outputs, its own scope and
/// imports, and whether the output's record declares operators.
fn function_record_remembered(
    registry: &HashMap<&str, &ClassDef>,
    called: &ClassDef,
) -> Option<String> {
    if !super::lookup::REGISTRY_STANDS.with(|stands| stands.get()) || function_record_memory_off() {
        return function_record_of(registry, called);
    }
    if let Some(told) = FUNCTION_RECORDS.with(|held| held.borrow().get(&called.name).cloned()) {
        return told;
    }
    let found = function_record_of(registry, called);
    FUNCTION_RECORDS.with(|held| held.borrow_mut().insert(called.name.clone(), found.clone()));
    found
}

/// Whether the record a function answers with is worked out afresh at
/// every call, as it was before: one binary, both halves of a timing.
fn function_record_memory_off() -> bool {
    std::env::var_os("OXIDELICA_NO_FUNCTION_RECORD_MEMORY").is_some()
}

/// The record class a function's one output is of, when that record
/// declares operators of its own.
///
/// Only such a record: that is what the reading is for, and a medium's
/// state answered by `setState` is a record nobody divides, whose body
/// is worked out by other roads that a record here would turn aside.
/// Asked by exact name, so no scan of the registry.
fn function_record_of(registry: &HashMap<&str, &ClassDef>, called: &ClassDef) -> Option<String> {
    let of = answered_record(registry, called)?;
    declares_operators(registry, &of.name).then(|| of.name.clone())
}

/// The record class a function's one output is of, operators or none.
fn answered_record<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    called: &ClassDef,
) -> Option<&'a ClassDef> {
    // The cheap questions first: this is asked of every call inside
    // every operator expression, and nearly every function answers with
    // a number. The class's own outputs are read before the ones it
    // inherits, and a built-in type says no before any lookup is paid
    // for.
    let own: Vec<&Component> = called
        .components
        .iter()
        .filter(|c| c.causality == Causality::Output)
        .collect();
    let held;
    let outputs: Vec<&Component> = if own.is_empty() && !called.extends.is_empty() {
        held = inlining::function_components(registry, called, 0);
        held.iter()
            .filter(|c| c.causality == Causality::Output)
            .collect()
    } else {
        own
    };
    let [output] = outputs.as_slice() else {
        return None;
    };
    if !output.dimensions.is_empty()
        || matches!(
            output.type_name.as_str(),
            "Real" | "Integer" | "Boolean" | "String"
        )
    {
        return None;
    }
    lookup(registry, &output.type_name, &called.name, &called.imports)
        .filter(|of| of.kind == ClassKind::Record)
}

/// The record class a value given to a record is of: what
/// `record_class_of` says, and a function's record whether it declares
/// operators or not, since all that is asked here is the order of its
/// fields.
pub(super) fn given_record_of(
    expr: &Expr,
    shapes: &Shapes,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
) -> Option<String> {
    if let Expr::Call(name, _) = expr {
        let called = lookup(registry, name, scope, imports)?;
        if called.kind == ClassKind::Function {
            return Some(answered_record(registry, called)?.name.clone());
        }
    }
    record_class_of(expr, shapes, registry, scope, imports)
}

/// Whether a record declares operators of its own: an operator record,
/// whose values the language means to be worked on whole. Asked by
/// exact name, so no scan of the registry.
pub(super) fn declares_operators(registry: &HashMap<&str, &ClassDef>, record: &str) -> bool {
    ["+", "-", "*", "/", "==", "constructor"]
        .iter()
        .any(|symbol| registry.contains_key(format!("{record}.'{symbol}'").as_str()))
}

/// Whether a function's record result is left unread as a record, as
/// it was before: one binary, both halves of the measurement.
fn function_records_off() -> bool {
    std::env::var_os("OXIDELICA_NO_FUNCTION_RECORDS").is_some()
}

/// The record class the elements of an array belong to, when they
/// belong to one: `V arr[3]` gives `V`. An array of records is filed
/// under both tables - a shape and a record class - and it is the
/// second that says what its elements are.
pub(super) fn element_record_of(expr: &Expr, shapes: &Shapes) -> Option<String> {
    let Expr::Ref(name) = expr else {
        return None;
    };
    shapes.sizes.get(name)?;
    shapes.records.get(name).cloned()
}

/// The same, with the fields of every base first.
///
/// `redeclare record extends ThermodynamicState` writes no fields and
/// means the ones it extends: a medium's state is what its base
/// declared, and a function taking that state was told it takes
/// nothing. A class's own declarations replace an inherited one of the
/// same name rather than joining it, so a record naming a field its
/// base also names has one field, not two.
pub(super) fn record_fields_of(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        };
        if let Some(base) = base {
            for field in record_fields_of(registry, base, depth + 1) {
                if !out.contains(&field) {
                    out.push(field);
                }
            }
        }
    }
    for component in &class.components {
        out.retain(|kept| kept != &component.name);
        out.push(component.name.clone());
    }
    out
}

/// Whether a record given to a record of another class is laid over it
/// by place, as it was: `OXIDELICA_RECORD_VALUES_BY_PLACE`, so that one
/// binary gives both halves of a measurement.
fn record_values_by_place() -> bool {
    std::env::var_os("OXIDELICA_RECORD_VALUES_BY_PLACE").is_some()
}

/// For each field of `to`, the place it holds in `from`, where the two
/// are different records with the same field names in another order.
///
/// `None` wherever place and name say the same, and where one holds more
/// fields than the other, which is refused where the values are counted.
/// As many fields under other names is a type error (6.4) nothing else
/// sees, so it is refused here.
pub(super) fn fields_by_name(
    registry: &HashMap<&str, &ClassDef>,
    to: &str,
    from: &str,
) -> Result<Option<Vec<usize>>, String> {
    if to == from || record_values_by_place() {
        return Ok(None);
    }
    let (Some(wanted), Some(given)) = (registry.get(to), registry.get(from)) else {
        return Ok(None);
    };
    let wanted = record_fields_of(registry, wanted, 0);
    let given = record_fields_of(registry, given, 0);
    if wanted == given || wanted.len() != given.len() {
        return Ok(None);
    }
    let mut places = Vec::with_capacity(wanted.len());
    for field in &wanted {
        match given.iter().position(|f| f == field) {
            Some(at) => places.push(at),
            None if records_of_any_names() => return Ok(None),
            None => {
                return Err(format!(
                    "a `{from}` is given where a `{to}` is wanted, and it has no field `{field}`"
                ))
            }
        }
    }
    Ok(Some(places))
}

/// Whether a record is laid over one whose fields have other names, as
/// it was: `OXIDELICA_RECORDS_OF_ANY_NAMES`, so that one binary gives
/// both halves of a measurement.
fn records_of_any_names() -> bool {
    std::env::var_os("OXIDELICA_RECORDS_OF_ANY_NAMES").is_some()
}

/// A record's value put in the order of the record it is equated with.
///
/// Both sides of `s = r` come out of the array layer as lists of their
/// fields, each in the order its own class declares them, and the two
/// lists are then matched by place. Records are compatible by the names
/// of their fields (6.4), so where the orders differ the value was laid
/// over the wrong ones: `a` of the one became `b` of the other. The
/// left side is written as names, which is what says at which level of
/// an array of records the fields begin.
pub(super) fn value_by_name(
    registry: &HashMap<&str, &ClassDef>,
    to: &str,
    from: &str,
    left: &Value,
    right: Value,
) -> Result<Value, String> {
    let Some(places) = fields_by_name(registry, to, from)? else {
        return Ok(right);
    };
    let Some(class) = registry.get(to) else {
        return Ok(right);
    };
    Ok(laid_by_name(
        &record_fields_of(registry, class, 0),
        &places,
        left,
        right,
    ))
}

fn laid_by_name(fields: &[String], places: &[usize], left: &Value, right: Value) -> Value {
    let (Value::Array(names), Value::Array(items)) = (left, &right) else {
        return right;
    };
    if names.len() != items.len() {
        return right;
    }
    let of_the_fields = names.len() == fields.len()
        && names.iter().zip(fields).all(|(name, field)| {
            let mut leaves = Vec::new();
            name.flatten_into(&mut leaves);
            matches!(leaves.first(), Some(Expr::Ref(path))
                if path.split('.').any(|part| part.split('[').next() == Some(field.as_str())))
        });
    if of_the_fields {
        return Value::Array(places.iter().map(|at| items[*at].clone()).collect());
    }
    let Value::Array(items) = right else {
        return right;
    };
    Value::Array(
        names
            .iter()
            .zip(items)
            .map(|(name, item)| laid_by_name(fields, places, name, item))
            .collect(),
    )
}

/// The function a record offers for an operator, by symbol and by how
/// many arguments it takes.
///
/// A symbol may name a function outright or a package of them, which
/// is how `'-'` holds both the subtraction and the negation.
pub(super) fn operator_function<'a>(
    registry: &HashMap<&str, &'a ClassDef>,
    record: &str,
    symbol: &str,
    arity: usize,
) -> Option<&'a ClassDef> {
    let named = registry.get(format!("{record}.'{symbol}'").as_str())?;
    // An input with a value of its own may be left out: `Complex(1)`
    // calls a constructor that takes a real part and an imaginary one
    // that stands at zero unless it is given.
    let takes = |class: &ClassDef| {
        // Through the gatherer: an operator function of a record may
        // extend one written elsewhere, and then takes what that base
        // declared rather than nothing.
        let held = inlining::function_components(registry, class, 0);
        let inputs: Vec<&Component> = held
            .iter()
            .filter(|c| c.causality == Causality::Input)
            .collect();
        let wanted = inputs.iter().filter(|c| c.binding.is_none()).count();
        (wanted..=inputs.len()).contains(&arity)
    };
    if named.kind == ClassKind::Function {
        return takes(named).then_some(*named);
    }
    let prefix = format!("{record}.'{symbol}'.");
    let mut inside: Vec<&&ClassDef> = registry
        .iter()
        .filter(|(name, class)| {
            name.starts_with(&prefix) && class.kind == ClassKind::Function && takes(class)
        })
        .map(|(_, class)| class)
        .collect();
    inside.sort_by_key(|class| class.name.clone());
    inside.first().map(|class| **class)
}

#[cfg(test)]
mod remembered {
    use super::*;

    /// What a function answers with is asked once per function while a
    /// registry stands: the reading is made of every call inside every
    /// operator expression, and paid afresh each time it carried most
    /// of what the ComplexMath series cost the library in names looked
    /// up. Both the answer and the refusal are remembered, and both stay
    /// the answers they were.
    #[test]
    fn a_functions_record_is_worked_out_once_while_the_registry_stands() {
        let classes = crate::parser::parse_file(
            "package L \
               operator record C Real re; Real im; \
                 encapsulated operator function '+' \
                   input C a; input C b; output C c; \
                 algorithm c := a; end '+'; \
               end C; \
               function base output C z; algorithm z := C(1, 2); end base; \
               function f extends base; end f; \
               function g input Real x; output Real y; algorithm y := x; end g; \
             end L;",
        )
        .unwrap();
        let registry: HashMap<&str, &ClassDef> =
            classes.iter().map(|c| (c.name.as_str(), c)).collect();
        let _standing = super::super::lookup::StandingNames::open();
        let asked = || super::super::lookup::counts().0;
        for (function, answer) in [("L.f", Some("L.C".to_string())), ("L.g", None)] {
            let before = asked();
            assert_eq!(
                function_record_remembered(&registry, registry[function]),
                answer
            );
            let first = asked() - before;
            let before = asked();
            assert_eq!(
                function_record_remembered(&registry, registry[function]),
                answer
            );
            assert_eq!(
                asked() - before,
                0,
                "{function}: the second asking is remembered"
            );
            if function == "L.f" {
                assert!(first > 0, "the first asking looks the output up");
            }
        }
    }
}

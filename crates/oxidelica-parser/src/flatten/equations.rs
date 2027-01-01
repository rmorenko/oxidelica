//! The equations of a class, put into the flat model: what it wrote
//! itself, what its algorithm sections come to, what its `when`
//! clauses say, and which branch of an `if` the compiler could settle.
//!
//! Carved out of `instantiate` unchanged.

use super::shapes::*;
use super::*;

/// One branch of an `if` at an event: its condition, where it has one,
/// and what each variable it names is given.
pub(super) type GivenBranch = (Option<Expr>, Vec<(String, Expr)>);

/// Record one `spatialDistribution` and give the equation section the
/// two boundary values in its place.
///
/// The arguments are checked here rather than at the run, since every
/// one of them but the two inputs is settled before it: a profile that
/// does not span the coordinate, or a pair of arrays of different
/// lengths, is a mistake in the model rather than in the arithmetic.
pub(super) fn spatial_transport(
    targets: &[Option<Expr>],
    arguments: &[Expr],
    prefix: &str,
    outers: &HashMap<String, String>,
    consts: &HashMap<String, f64>,
    acc: &mut Flat,
) -> Result<(), String> {
    if arguments.len() != 6 {
        return Err(format!(
            "spatialDistribution takes in0, in1, x, positiveVelocity, \
             initialPoints and initialValues, but got {} arguments",
            arguments.len()
        ));
    }
    if targets.len() != 2 {
        return Err("spatialDistribution fills two values, `(out0, out1)`".to_string());
    }
    let numbers = |expr: &Expr, what: &str| -> Result<Vec<f64>, String> {
        let Expr::Array(items) = expr else {
            return Err(format!("spatialDistribution needs an array for {what}"));
        };
        items
            .iter()
            .map(|item| {
                const_eval(item, consts).ok_or_else(|| {
                    format!("{what} of spatialDistribution must be known before the run")
                })
            })
            .collect()
    };
    let initial_points = numbers(&arguments[4], "initialPoints")?;
    let initial_values = numbers(&arguments[5], "initialValues")?;
    if initial_points.len() != initial_values.len() {
        return Err(format!(
            "spatialDistribution has {} initialPoints against {} initialValues",
            initial_points.len(),
            initial_values.len()
        ));
    }
    if initial_points.len() < 2
        || initial_points.first() != Some(&0.0)
        || initial_points.last() != Some(&1.0)
    {
        return Err("initialPoints of spatialDistribution must span 0 to 1".to_string());
    }
    if initial_points.windows(2).any(|pair| pair[1] < pair[0]) {
        return Err("initialPoints of spatialDistribution must not decrease".to_string());
    }
    let named = |target: &Option<Expr>, which: &str| -> Result<String, String> {
        match target {
            Some(Expr::Ref(name)) => Ok(name.clone()),
            _ => Err(format!(
                "the {which} of spatialDistribution must be a variable"
            )),
        }
    };
    acc.transports.push(SpatialTransport {
        out0: named(&targets[0], "first output")?,
        out1: named(&targets[1], "second output")?,
        in0: prefix_expr(&arguments[0], prefix, outers),
        in1: prefix_expr(&arguments[1], prefix, outers),
        x: prefix_expr(&arguments[2], prefix, outers),
        positive: prefix_expr(&arguments[3], prefix, outers),
        initial_points,
        initial_values,
    });
    Ok(())
}

/// A model's `algorithm` and `initial algorithm` sections, executed
/// symbolically: what comes out is one equation per variable assigned,
/// which is what the rest of the pipeline understands.
///
/// Moved out of `instantiate` unchanged.
#[expect(clippy::too_many_arguments)]
fn run_algorithm_sections(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    acc: &mut Flat,
    depth: usize,
    imports: &[(String, String)],
    outers: &HashMap<String, String>,
    sizes: &HashMap<String, Vec<i64>>,
    local_consts: &HashMap<String, f64>,
    expand_here: &ExpandHere<'_>,
) -> Result<(), String> {
    let scope = class.name.as_str();
    let no_loop_vars = HashMap::new();
    let resolve_here =
        |expr: &Expr| -> Result<Expr, String> { expand_here(expr, &HashMap::new())?.scalar() };
    // An `algorithm` section of a model is executed symbolically: what
    // comes out is one equation per variable it assigns, which is what
    // the rest of the pipeline understands.
    if class.kind != ClassKind::Function && !class.algorithm.is_empty() {
        // A `when` written among the statements is an event, not a
        // step of the algorithm: it becomes a clause of its own and
        // the rest of the section runs without it.
        let mut plain = Vec::new();
        // The names the `when`s before this one assign. The section is
        // one list of statements, so a later `when` that turns true at
        // the same instant reads them as the earlier one left them.
        let mut left_by_earlier: HashSet<String> = HashSet::new();
        for statement in &class.algorithm {
            let Statement::When(branches) = statement else {
                plain.push(statement.clone());
                continue;
            };
            let mut lifted = Vec::new();
            let mut left_here: Vec<String> = Vec::new();
            for branch in branches {
                // The body of a `when` is an algorithm like any other:
                // it may hold an `if`, a loop, or a write to one
                // element. Running it is what says which names it
                // leaves changed and what each of them is worth, and
                // that is exactly what an event does.
                let mut written: HashMap<String, Expr> = HashMap::new();
                let mut order: Vec<String> = Vec::new();
                let mut checked: Vec<(Expr, String)> = Vec::new();
                let _at_an_event = statements::InWhen::body();
                match statements::execute(
                    &branch.body,
                    &mut written,
                    &mut order,
                    &mut checked,
                    local_consts,
                    sizes,
                    registry,
                    scope,
                    imports,
                    depth,
                    false,
                )? {
                    Flow::Normal => {}
                    Flow::Break => {
                        return Err("`break` outside of a loop, inside a `when`".to_string())
                    }
                    Flow::Return => {
                        return Err(
                            "`return` belongs in a function, not a `when` of a model".to_string()
                        )
                    }
                }
                for (condition, message) in checked {
                    acc.asserts.push((resolve_here(&condition)?, message));
                }
                let mut actions = Vec::new();
                // What the run gave each name is written in the world
                // the body was entered with, where a name it assigns
                // still holds what it held before the event. The
                // actions are carried out one after another, each
                // seeing what the one before it wrote, so a name read
                // that way has to say so: `n := n + 1; if n == 2 then
                // y := time` came out as `n = n + 1` and a `y` whose
                // `n` was the entry value, then read as the one just
                // assigned, and the branch fired one tick early.
                let entered: HashSet<&str> = if when_reads_in_order() {
                    HashSet::new()
                } else {
                    order.iter().map(String::as_str).collect()
                };
                for (at, target) in order.iter().enumerate() {
                    // Every name the run put in the order it also gave
                    // a value; there is nothing to say about one that
                    // is not there.
                    let Some(value) = written.get(target) else {
                        continue;
                    };
                    // What an earlier `when` of the section assigned is
                    // read bare as long as this body has not written
                    // over it: where that one fired it is what it left,
                    // and where it did not it is what `pre` says. Once
                    // written over, nothing holds the value in between.
                    let mut before = entered.clone();
                    if !left_by_earlier.is_empty() && !entered.is_empty() {
                        before.retain(|name| !left_by_earlier.contains(*name));
                        let reads =
                            |gone: &str| as_entered(value, &HashSet::from([gone])) != *value;
                        if let Some(lost) = order[..at]
                            .iter()
                            .find(|gone| left_by_earlier.contains(*gone) && reads(gone))
                        {
                            return Err(format!(
                                "`{target}` is given a value in a `when` that reads `{lost}` as an \
                                 earlier `when` of the section left it, after this one has written \
                                 over it"
                            ));
                        }
                    }
                    let value = as_entered(value, &before);
                    // A vector assigned whole - `state := initialState(
                    // localSeed, globalSeed)` of the random generators,
                    // or plainly `st := {1, 2}` - is one action per
                    // element, as the same assignment among the
                    // equations already is. Taken as one scalar it was
                    // refused for an array standing where a scalar was
                    // expected.
                    if std::env::var_os("OXIDELICA_NO_WHEN_ARRAY_ACTIONS").is_none() {
                        if let Value::Array(_) = expand_here(&value, &HashMap::new())? {
                            let places = expand_here(&Expr::Ref(target.clone()), &no_loop_vars)?;
                            let values = expand_here(&value, &no_loop_vars)?;
                            let (mut places_flat, mut values_flat) = (Vec::new(), Vec::new());
                            places.flatten_into(&mut places_flat);
                            values.flatten_into(&mut values_flat);
                            if places_flat.len() != values_flat.len() {
                                return Err(format!(
                                    "`{target}` is given {} value(s) for {} element(s) in a `when`",
                                    values_flat.len(),
                                    places_flat.len()
                                ));
                            }
                            for (place, element) in places_flat.into_iter().zip(values_flat) {
                                let Expr::Ref(place) = place else {
                                    return Err(format!(
                                        "an element of `{target}` assigned in a `when` is not a name"
                                    ));
                                };
                                actions.push(WhenAction::Assign(place, element));
                            }
                            continue;
                        }
                    }
                    actions.push(WhenAction::Assign(
                        flat_name(target, prefix, outers),
                        resolve_here(&value)?,
                    ));
                }
                left_here.extend(order);
                let condition = branch
                    .condition
                    .as_ref()
                    .ok_or_else(|| "a `when` has no `else`".to_string())?;
                for condition in when_conditions(condition, expand_here)? {
                    lifted.push(WhenBranch {
                        condition,
                        actions: actions.clone(),
                    });
                }
            }
            // `OXIDELICA_WHENS_APART=1` keeps each `when` blind to the
            // ones before it, so that one binary gives both numbers.
            if std::env::var_os("OXIDELICA_WHENS_APART").is_none() {
                left_by_earlier.extend(left_here);
            }
            acc.when_clauses.push(WhenClause {
                branches: lifted,
                origin: acc.origin.clone(),
            });
        }
        let mut bindings: HashMap<String, Expr> = HashMap::new();
        let mut assigned: Vec<String> = Vec::new();
        let mut section_asserts: Vec<(Expr, String)> = Vec::new();
        match statements::execute(
            &plain,
            &mut bindings,
            &mut assigned,
            &mut section_asserts,
            local_consts,
            sizes,
            registry,
            scope,
            imports,
            depth,
            false,
        )? {
            Flow::Normal => {}
            Flow::Break => return Err("`break` outside of a loop".to_string()),
            Flow::Return => {
                return Err("`return` belongs in a function, not a model algorithm".to_string())
            }
        }
        // Checks written among the statements are checks of the model,
        // and carry its prefix like everything else it says.
        for (condition, message) in section_asserts {
            acc.asserts.push((resolve_here(&condition)?, message));
        }
        let boundary = acc.equations.len();
        for name in assigned {
            let value = bindings
                .get(&name)
                .ok_or_else(|| format!("`{name}` is assigned by the algorithm but has no value"))?;
            // Both sides may be arrays: `w := v .* k` assigns a whole
            // one, and comes out as one equation per element.
            push_equations(
                &expand_here(&Expr::Ref(name.clone()), &no_loop_vars)?,
                &expand_here(value, &no_loop_vars)?,
                acc,
            )?;
        }
        // An algorithm that writes one element of an array writes the
        // whole of it (11.1.2): the elements it leaves alone are
        // initialised from their start, every time the section runs.
        // `m[2] := time` was refused as nothing determining `m[1]`.
        if std::env::var_os("OXIDELICA_NO_ALGORITHM_ARRAY_START").is_none() {
            let written: HashSet<String> = acc.equations[boundary..]
                .iter()
                .filter_map(|e| match &e.lhs {
                    Expr::Ref(n) => Some(n.clone()),
                    _ => None,
                })
                .collect();
            let bases: HashSet<&str> = written
                .iter()
                .filter(|n| n.ends_with(']'))
                .filter_map(|n| n.split_once('[').map(|(b, _)| b))
                .collect();
            let mut held = Vec::new();
            for component in &acc.components {
                let Some((base, _)) = component.name.split_once('[') else {
                    continue;
                };
                if !component.name.ends_with(']')
                    || !bases.contains(base)
                    || written.contains(&component.name)
                    || component.variability != Variability::Continuous
                {
                    continue;
                }
                let Some(start) = component.start.clone() else {
                    continue;
                };
                held.push(EquationItem {
                    lhs: Expr::Ref(component.name.clone()),
                    rhs: start,
                    origin: acc.origin.clone(),
                });
            }
            acc.equations.extend(held);
        }
    }

    // `initial algorithm` runs once, before the simulation starts. It
    // is executed the same way, and what it assigns is an equation of
    // the initial system: the statements are what decide where the
    // variables begin rather than how they move.
    if class.kind != ClassKind::Function && !class.initial_algorithm.is_empty() {
        if class
            .initial_algorithm
            .iter()
            .any(|s| matches!(s, Statement::When(_)))
        {
            return Err(
                "a `when` belongs in an algorithm that runs, not an initial one".to_string(),
            );
        }
        let mut bindings: HashMap<String, Expr> = HashMap::new();
        let mut assigned: Vec<String> = Vec::new();
        let mut section_asserts: Vec<(Expr, String)> = Vec::new();
        match statements::execute(
            &class.initial_algorithm,
            &mut bindings,
            &mut assigned,
            &mut section_asserts,
            local_consts,
            sizes,
            registry,
            scope,
            imports,
            depth,
            false,
        )? {
            Flow::Normal => {}
            Flow::Break => return Err("`break` outside of a loop".to_string()),
            Flow::Return => {
                return Err("`return` belongs in a function, not a model algorithm".to_string())
            }
        }
        for (condition, message) in section_asserts {
            acc.asserts.push((resolve_here(&condition)?, message));
        }
        // `push_equations` writes where ordinary equations go; what it
        // wrote here is the initial system, so it is moved across.
        let boundary = acc.equations.len();
        for name in assigned {
            let value = bindings.get(&name).ok_or_else(|| {
                format!("`{name}` is assigned by the initial algorithm but has no value")
            })?;
            push_equations(
                &expand_here(&Expr::Ref(name.clone()), &no_loop_vars)?,
                &expand_here(value, &no_loop_vars)?,
                acc,
            )?;
        }
        let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
        acc.initial_equations.extend(written);
    }

    Ok(())
}

/// One equation that fills several targets at once, where it is one:
/// `(r, a, b, ku) = lowPass(cr, c0, c1, f_cut)` names four variables
/// and one call, and a skipped slot costs its output nothing since the
/// expression is never used.
///
/// `false` where the equation was not a tuple after all, and the
/// caller reads it the ordinary way.
///
/// Moved out of `flatten_equations` unchanged.
#[expect(clippy::too_many_arguments)]
fn one_tuple_equation(
    equation: &EquationItem,
    acc: &mut Flat,
    _class: &ClassDef,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    prefix: &str,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
    sizes_here: &HashMap<String, Vec<i64>>,
    local_consts: &HashMap<String, f64>,
    records_here: &HashMap<String, String>,
    expand_here: &ExpandHere<'_>,
) -> Result<bool, String> {
    let no_loop_vars = HashMap::new();
    let Expr::Tuple(targets) = &equation.lhs else {
        return Ok(false);
    };
    let rhs = substitute_class_constants(&equation.rhs, registry, scope, imports, shadow);
    let rhs = prefix_expr(&rhs, prefix, outers);
    let Expr::Call(name, raw_args) = &rhs else {
        return Err("the right side of a tuple equation must be a function call".into());
    };
    // `spatialDistribution` fills a pair the way a function
    // does, but there is no body to inline: what it stands for
    // is a profile the run carries, so it is recorded here and
    // the equation becomes the two boundary values.
    if name == "spatialDistribution" {
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars: &no_loop_vars,
            consts: local_consts,
            records: records_here,
        };
        let arguments = raw_args
            .iter()
            .map(|arg| Ok(expand(arg, &shapes, registry, scope, imports, 0)?.into_expr()))
            .collect::<Result<Vec<Expr>, String>>()?;
        // The targets go through the usual pipeline, so the
        // names recorded are the flat ones.
        let mut named = Vec::new();
        for target in targets {
            let Some(target) = target else {
                named.push(None);
                continue;
            };
            named.push(Some(expand_here(target, &no_loop_vars)?.into_expr()));
        }
        spatial_transport(&named, &arguments, prefix, outers, local_consts, acc)?;
        return Ok(true);
    }
    let shapes = Shapes {
        sizes: sizes_here,
        loop_vars: &no_loop_vars,
        consts: local_consts,
        records: records_here,
    };
    let target = |target: &Expr| expand_here(target, &no_loop_vars);
    for (lhs, rhs) in tuple_sides(targets, &rhs, &shapes, registry, scope, imports, &target)? {
        push_equations(&lhs, &rhs, acc)?;
    }
    Ok(true)
}

/// How the targets of a tuple and the call that fills it come out where
/// the tuple stands.
pub(super) type TupleHere<'a> =
    &'a dyn Fn(&[Option<Expr>], &Expr) -> Result<Vec<(Value, Value)>, String>;

/// Whether a tuple is read at the top of a class and in a branch the
/// compiler settles and nowhere else: `OXIDELICA_TUPLES_AT_THE_TOP=1`.
fn tuples_at_the_top() -> bool {
    static TOP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *TOP.get_or_init(|| std::env::var_os("OXIDELICA_TUPLES_AT_THE_TOP").is_some())
}

/// The targets of an equation that fills several at once, for one that
/// stands in a loop, in a branch the run chooses or among the initial
/// equations (8.3.1, 12.4.3).
pub(super) fn targets_below(equation: &EquationItem) -> Option<&[Option<Expr>]> {
    match &equation.lhs {
        Expr::Tuple(targets) if !tuples_at_the_top() => Some(targets),
        _ => None,
    }
}

/// The two sides of each equation a tuple comes to, one for every slot
/// that is not skipped. `rhs` is the call as this instance reads it.
pub(super) fn tuple_sides(
    targets: &[Option<Expr>],
    rhs: &Expr,
    shapes: &Shapes<'_>,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    imports: &[(String, String)],
    target_here: &dyn Fn(&Expr) -> Result<Value, String>,
) -> Result<Vec<(Value, Value)>, String> {
    let Expr::Call(name, raw_args) = rhs else {
        return Err("the right side of a tuple equation must be a function call".into());
    };
    let function = lookup(registry, name, scope, imports)
        .filter(|c| c.kind == ClassKind::Function)
        .ok_or_else(|| format!("`{name}` is not a function, so it cannot fill a tuple"))?;
    let values = raw_args
        .iter()
        .map(|arg| expand(arg, shapes, registry, scope, imports, 0))
        .collect::<Result<Vec<_>, String>>()?;
    let argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
    let arguments: Vec<Expr> = values.into_iter().map(|value| value.into_expr()).collect();
    let asked = inlining::AskedAs::of_a_tuple(name, function, registry, scope, imports);
    let attempt = inlining::inline_function_outputs(
        function,
        &arguments,
        &argument_shapes,
        shapes.consts,
        registry,
        0,
    );
    // A tuple equation whose body hunts through a table with a `while`
    // takes what the walk answers with, the way the same call does in
    // an algorithm or inside `when`: `(x, i) = interpolate(tabx, taby,
    // time)` asks which row holds `time`, and that is what the run
    // decides. The same narrowing as the algorithm's door - a table
    // among the arguments - since a body that merely nests deeply
    // inlines well and costs the corpus when walked.
    let walk_door = std::env::var_os("OXIDELICA_NO_TUPLE_WALK").is_none();
    let outputs = match attempt {
        Ok(outputs) => outputs,
        Err(why)
            if walk_door
                && why.starts_with(algorithms::UNDECIDABLE_LOOP)
                && carried::walkable(function, registry).is_ok()
                && inlining::carried_by_the_run(&arguments)
                && arguments
                    .iter()
                    .any(|argument| matches!(argument, Expr::Array(_))) =>
        {
            super::names::stands_for_the_run(name, scope);
            super::names::stands_for_the_run(&function.name, scope);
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
    let mut sides = Vec::new();
    for (slot, (_, value)) in targets.iter().zip(outputs) {
        let Some(target) = slot else { continue };
        // The target goes through the usual pipeline; the
        // inlined value is already resolved and only needs the
        // array layer, or a second prefix would corrupt it.
        let lhs = target_here(target)?;
        sides.push((lhs, expand(&value, shapes, registry, scope, imports, 0)?));
    }
    Ok(sides)
}

/// What the pass before this one gathered about the connections: the
/// roots of the overconstrained graph and how many `connect` equations
/// named each port. `answered` is what says a pass has been made - a
/// model with no overconstrained loop has no roots in earnest, so
/// emptiness says nothing.
pub(super) struct Graph<'a> {
    pub(super) known_roots: &'a HashMap<String, bool>,
    pub(super) known_rooted: &'a HashMap<String, bool>,
    pub(super) known_counts: &'a HashMap<String, f64>,
    pub(super) answered: bool,
}

/// The `if` equations of a class: the branch that holds contributes its
/// equations, the others contribute nothing. Conditions are structural,
/// so they must be constant at compile time.
///
/// The `when` clauses and graph clauses inside a branch the compiler
/// picked are gathered as they are met: they belong to the class as
/// much as the ones it wrote outright.
///
/// Moved out of `flatten_equations` unchanged.
#[expect(clippy::too_many_arguments)]
fn flatten_if_equations<'a>(
    class: &'a ClassDef,
    acc: &mut Flat,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    prefix: &str,
    imports: &[(String, String)],
    outers: &HashMap<String, String>,
    sizes_here: &HashMap<String, Vec<i64>>,
    local_consts: &HashMap<String, f64>,
    records_here: &HashMap<String, String>,
    expand_here: &ExpandHere<'_>,
    resolve_here: &dyn Fn(&Expr) -> Result<Expr, String>,
    take_checks: &dyn Fn(&Expr, &mut Flat) -> Result<(), String>,
    tuple_equation: &dyn Fn(&EquationItem, &mut Flat) -> Result<bool, String>,
    tuple_here: TupleHere<'_>,
    graph: &Graph<'_>,
    whens_from_branches: &mut Vec<&'a WhenClause>,
    graph_from_branches: &mut Vec<&'a GraphClause>,
) -> Result<(), String> {
    let no_loop_vars = HashMap::new();
    // What the strings of the model settled so far are worth, by flat
    // path: `if settings.layout == "Y3" then` decides on one. Taken
    // once for the class, since nothing below settles a string.
    let texts = if class.if_equations.is_empty()
        || std::env::var_os("OXIDELICA_NO_TEXT_CONDITIONS").is_some()
    {
        HashMap::new()
    } else {
        acc.texts.clone()
    };
    let Graph {
        known_roots,
        known_rooted,
        known_counts,
        answered,
    } = *graph;
    for if_equation in &class.if_equations {
        let mut env = acc.const_values.clone();
        env.extend(local_consts.iter().map(|(k, v)| (k.clone(), *v)));
        // A structural condition picks one branch and the model is
        // built from it. A condition only the run holds decides
        // nothing here, so every branch must contribute the same
        // number of equations and each position becomes one equation
        // that chooses its residual as it goes.
        // A condition is read with the constants of the classes it
        // names put in first: `smoothness == Smoothness.LinearSegments`
        // compares a parameter against an enumeration literal, and
        // neither is a name the environment holds on its own. A
        // question about the connection graph is answered from the
        // roots, which are in hand on the pass that follows the one
        // that drew them.
        let settle = |condition: &Expr| {
            let named = substitute_class_constants(condition, registry, scope, imports, &[]);
            if let Some(value) = const_eval(&named, &env) {
                return Some(value);
            }
            // A condition may ask how long something is rather than
            // what it is worth: `if size(u, 1) > 0 then y = k*u; else
            // y = 0` is how the standard library writes a block that
            // also works over nothing. The shapes are settled by now,
            // and read under the instance path - the condition says
            // `u` and the table holds `sum.u`. Left undecided, such an
            // `if` leaves one equation per position choosing its
            // residual, and a clocked `y` with nothing assigning it.
            // Under the instance path from here on: the tables of
            // shapes and of graph answers are both kept that way.
            let asked = prefix_expr(&named, prefix, outers);
            if let Some(value) = settled_by_shape(&asked, local_consts, sizes_here) {
                return Some(value);
            }
            // A comparison of strings the model has settled - kept
            // under the instance path like everything else here.
            if !texts.is_empty() {
                if let Some(value) = strings::fold(&asked, &texts, &env)
                    .ok()
                    .and_then(|folded| const_eval(&folded, &env))
                {
                    return Some(value);
                }
            }
            if !answered {
                return None;
            }
            let told = answer_graph_queries(&asked, known_roots, known_rooted, known_counts);
            const_eval(&told, &env)
        };
        let decidable = if_equation.branches.iter().all(|branch| {
            branch
                .condition
                .as_ref()
                .is_none_or(|condition| settle(condition).is_some())
        });
        // A condition that asks the graph where the graph has not been
        // drawn cannot be answered here, and the branches of such an
        // `if` are not balanced - a body that is a root carries states
        // and one that is not carries none. So it is set aside, and
        // the whole model is built again once the graph is in.
        if !decidable && !answered && asks_the_graph(if_equation) {
            acc.graph_asked = true;
            // What the `if` says about the graph itself cannot wait
            // for the graph. `if enforceStates then
            // Connections.branch(frame_a.R, frame_b.R); if
            // Connections.rooted(frame_a.R) then ...` is one chain
            // once the inner `if` is folded in, and setting it all
            // aside left the branch out of the graph the second pass
            // asks about - so `rooted` found no node to answer for.
            // Whatever the graph answers, the clauses taken are the
            // same, and those are drawn now.
            if std::env::var_os("OXIDELICA_NO_GRAPH_BEFORE_GRAPH").is_none() {
                if let Some(clauses) = graph_whatever_answered(if_equation, &settle) {
                    graph_from_branches.extend(clauses);
                }
            }
            continue;
        }
        if !decidable {
            let unroll_here = |loop_eq: &ForEquation, acc: &mut Flat| {
                unroll(
                    loop_eq,
                    &HashMap::new(),
                    local_consts,
                    prefix,
                    outers,
                    sizes_here,
                    records_here,
                    registry,
                    scope,
                    imports,
                    acc,
                )
            };
            push_conditional(
                if_equation,
                &class.name,
                resolve_here,
                expand_here,
                tuple_here,
                Some(&unroll_here),
                &no_loop_vars,
                acc,
            )?;
            continue;
        }
        let mut chosen = None;
        for branch in &if_equation.branches {
            match &branch.condition {
                None => {
                    chosen = Some(branch);
                    break;
                }
                Some(condition) => {
                    let value = settle(condition).ok_or_else(|| {
                        format!(
                            "condition of an `if` equation in `{}` is not a compile-time constant",
                            class.name
                        )
                    })?;
                    if value != 0.0 {
                        chosen = Some(branch);
                        break;
                    }
                }
            }
        }
        let Some(branch) = chosen else { continue };
        // The branch is the one taken, so its checks hold outright.
        for (condition, message) in &branch.asserts {
            acc.asserts
                .push((resolve_here(condition)?, message.clone()));
        }
        whens_from_branches.extend(branch.whens.iter());
        graph_from_branches.extend(branch.graph.iter());
        for call in &branch.calls {
            take_checks(call, acc)?;
        }
        for loop_eq in &branch.loops {
            let boundary = acc.equations.len();
            unroll(
                loop_eq,
                &HashMap::new(),
                local_consts,
                prefix,
                outers,
                sizes_here,
                records_here,
                registry,
                scope,
                imports,
                acc,
            )?;
            // A loop inside an initial `if` is as initial as the rest
            // of the branch.
            if if_equation.initial && !initial_loops_run() {
                let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
                acc.initial_equations.extend(written);
            }
        }
        for equation in &branch.equations {
            let boundary = acc.equations.len();
            if tuple_equation(equation, acc)? {
                if if_equation.initial && !tuples_at_the_top() {
                    let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
                    acc.initial_equations.extend(written);
                }
                continue;
            }
            // An `if` written in an `initial equation` section says
            // where the run begins, so what its branch holds joins the
            // initial equations rather than the running ones - the
            // integrator's `if initType == ... then y = y_start` is
            // one, and read as an ordinary equation it left the model
            // with one equation more than it had unknowns.
            let boundary = acc.equations.len();
            push_equations(
                &expand_here(&equation.lhs, &no_loop_vars)?,
                &expand_here(&equation.rhs, &no_loop_vars)?,
                acc,
            )?;
            if if_equation.initial {
                let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
                acc.initial_equations.extend(written);
            }
        }
        for (a, b) in &branch.connects {
            let shapes = Shapes {
                sizes: sizes_here,
                loop_vars: &no_loop_vars,
                consts: local_consts,
                records: records_here,
            };
            push_connects(a, b, &shapes, prefix, outers, registry, scope, imports, acc)?;
        }
    }

    Ok(())
}

/// The `when` clauses of a class: what it says outright, and what the
/// branches the compiler picked said as well.
///
/// A `when` is an event and what to do at it - assign, reinitialize,
/// check - and each of those is read the way an equation is, with the
/// arrays expanded and the names of this class put on.
///
/// Moved out of `flatten_equations` unchanged.
#[expect(clippy::too_many_arguments)]
fn flatten_when_clauses(
    class: &ClassDef,
    acc: &mut Flat,
    registry: &HashMap<&str, &ClassDef>,
    scope: &str,
    prefix: &str,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
    sizes_here: &HashMap<String, Vec<i64>>,
    local_consts: &HashMap<String, f64>,
    records_here: &HashMap<String, String>,
    expand_here: &ExpandHere<'_>,
    resolve_here: &dyn Fn(&Expr) -> Result<Expr, String>,
    take_checks: &dyn Fn(&Expr, &mut Flat) -> Result<(), String>,
    whens_from_branches: &[&WhenClause],
) -> Result<(), String> {
    let no_loop_vars = HashMap::new();
    for clause in class
        .when_clauses
        .iter()
        .chain(whens_from_branches.iter().copied())
    {
        let mut branches = Vec::new();
        for branch in &clause.branches {
            let mut actions = Vec::new();
            for action in &branch.actions {
                match action {
                    WhenAction::Reinit(state, value) => actions.push(WhenAction::Reinit(
                        flat_name(state, prefix, outers),
                        resolve_here(value)?,
                    )),
                    // A `when` may give a whole array at once -
                    // `y = u` between two vectors is how the clocked
                    // samplers pass a bus through - and an event
                    // assigns one variable, so it is taken apart the
                    // way an equation between arrays is: one
                    // assignment per element, refusing sides that do
                    // not have the same shape. A scalar target goes
                    // the short way, which is every other `when` in
                    // the library.
                    WhenAction::Assign(target, value) => {
                        let named = flat_name(target, prefix, outers);
                        let given = expand_here(value, &HashMap::new())?;
                        // The shapes are filed under the full path, and
                        // the target is written as this class named it,
                        // so it is the flat name that finds one.
                        match sizes_here.get(&named).filter(|shape| !shape.is_empty()) {
                            None => actions.push(WhenAction::Assign(named, given.scalar()?)),
                            Some(shape) => {
                                let mut elements = Vec::new();
                                given.flatten_into(&mut elements);
                                let wanted: usize =
                                    shape.iter().map(|length| *length as usize).product();
                                if elements.len() != wanted {
                                    return Err(format!(
                                        "`{named}` is given {} value(s) at an event and holds                                          {wanted}",
                                        elements.len()
                                    ));
                                }
                                for (indices, one) in index_tuples(shape).into_iter().zip(elements)
                                {
                                    actions.push(WhenAction::Assign(
                                        element_name(&named, &indices),
                                        one,
                                    ));
                                }
                            }
                        }
                    }
                    WhenAction::Terminate(message) => {
                        actions.push(WhenAction::Terminate(message.clone()))
                    }
                    // A call on its own at an event: nothing takes its
                    // outputs, so what the compiler can have of it is
                    // the checks its body makes - the same as a call
                    // standing among the equations. The effect itself,
                    // closing a file at `terminal()`, is one this
                    // compiler has no way to have.
                    WhenAction::Call(name, args) => {
                        take_checks(&Expr::Call(name.clone(), args.clone()), acc)?;
                    }
                    // A check made when the event fires: the names it
                    // was written with are this class's, so it is
                    // resolved here like any other expression - once.
                    // Resolving puts this class's prefix on, and
                    // expanding what came back put it on a second
                    // time: a state of `stop1` reached the run as
                    // `stop1.stop1.s`, a name the flat model never
                    // declared, and every `when` check naming a
                    // variable of its own component died that way.
                    WhenAction::Assert(condition, message) => actions.push(WhenAction::Assert(
                        resolve_here(condition)?,
                        message.clone(),
                    )),
                    // `if c then x = a; else x = b; end if;` at an
                    // event: what `x` is given depends on the
                    // condition, so it gets one assignment whose value
                    // is the choice. A branch that says nothing about
                    // a variable leaves it what it had, which is what
                    // `pre` of it is.
                    WhenAction::Choice(chosen) => {
                        // A condition the compiler can settle picks its
                        // branch here rather than becoming a choice the
                        // run makes. `if inferFactor then superSample(u)
                        // else superSample(u, factor)` is how the
                        // clocked library writes a block that either
                        // takes its factor or works it out, and folding
                        // both branches into one value works out a
                        // `superSample` by a factor the model said to
                        // ignore - a guess, and the clock inference
                        // then has a constraint nobody wrote.
                        let settled = |condition: &Expr| -> Option<bool> {
                            let named = substitute_class_constants(
                                condition, registry, scope, imports, shadow,
                            );
                            let named = prefix_expr(&named, prefix, outers);
                            const_eval(&named, local_consts).map(|value| value != 0.0)
                        };
                        // What is settled is struck out rather than
                        // answered apart: a branch whose condition is
                        // false cannot be taken, and once a condition
                        // is true nothing written after it can be, so
                        // the first such branch becomes the plain
                        // `else` and the rest fall away.
                        //
                        // Written as a thinning of the list, so that
                        // everything below - the refusal of what an
                        // event cannot hold, and the `pre(target)` a
                        // variable keeps when no branch speaks for it
                        // - applies to a settled `if` exactly as it
                        // applies to one the run decides.
                        let mut live: Vec<(Option<&Expr>, &Vec<EquationItem>)> = Vec::new();
                        for branch in &chosen.branches {
                            match branch.condition.as_ref() {
                                None => {
                                    live.push((None, &branch.equations));
                                    break;
                                }
                                Some(condition) => match settled(condition) {
                                    Some(false) => continue,
                                    Some(true) => {
                                        live.push((None, &branch.equations));
                                        break;
                                    }
                                    None => live.push((Some(condition), &branch.equations)),
                                },
                            }
                        }

                        let mut targets: Vec<String> = Vec::new();
                        let mut branches: Vec<GivenBranch> = Vec::new();
                        // Every branch is asked what it holds, struck
                        // out or not: an `if` at an event gives values,
                        // and a branch that draws a connection or makes
                        // a check is refused whether or not the
                        // compiler could see it was never taken.
                        for branch in &chosen.branches {
                            // A connection is drawn once and for all,
                            // and a check has nowhere to go from here;
                            // what an `if` at an event holds is values.
                            if !branch.connects.is_empty()
                                || !branch.loops.is_empty()
                                || !branch.asserts.is_empty()
                                || !branch.whens.is_empty()
                                // A branch whose only calls are
                                // `Streams.print` gives values to
                                // nothing: the QuasiStatic machines warn
                                // that way under `when initial()`.
                                // OXIDELICA_NO_WHEN_PRINT refuses it again.
                                || (!branch.calls.is_empty()
                                    && !(std::env::var_os("OXIDELICA_NO_WHEN_PRINT").is_none()
                                        && branch.calls.iter().all(|call| {
                                            matches!(call, Expr::Call(name, _)
                                                if lookup(registry, name, scope, imports)
                                                    .is_some_and(|c| c.name == "Modelica.Utilities.Streams.print"))
                                        })))
                                || !branch.graph.is_empty()
                            {
                                return Err(
                                    "an `if` inside `when` gives values to variables".to_string()
                                );
                            }
                            // A variable named by any branch is one
                            // this `if` speaks about, struck out or
                            // not: at a tick where nothing is taken it
                            // keeps the value it had, and that is an
                            // assignment the model still needs.
                            for equation in &branch.equations {
                                let Expr::Ref(target) = &equation.lhs else {
                                    return Err("an `if` inside `when` gives values to variables"
                                        .to_string());
                                };
                                let target = flat_name(target, prefix, outers);
                                // A whole array is one target per
                                // element, as the plain assignment at
                                // an event above already makes it.
                                let elements = match when_choice_arrays() {
                                    true => sizes_here
                                        .get(&target)
                                        .filter(|shape| !shape.is_empty())
                                        .map(|shape| {
                                            index_tuples(shape)
                                                .into_iter()
                                                .map(|indices| element_name(&target, &indices))
                                                .collect::<Vec<_>>()
                                        }),
                                    false => None,
                                };
                                for target in elements.unwrap_or_else(|| vec![target]) {
                                    if !targets.contains(&target) {
                                        targets.push(target);
                                    }
                                }
                            }
                        }
                        // What is built is built from the branches that
                        // are still standing, with their conditions as
                        // the compiler settled them.
                        for (condition, equations) in live {
                            let mut given = Vec::new();
                            for equation in equations {
                                let Expr::Ref(target) = &equation.lhs else {
                                    unreachable!("every branch was checked above");
                                };
                                let named = flat_name(target, prefix, outers);
                                // The bSav of the Preisach hysteresis is
                                // given `cat(1, {bSavI}, fill(...))` in
                                // one branch and `pre(bSav)` in another:
                                // an array on each side, taken apart
                                // into one value per element.
                                if let Some(shape) = sizes_here
                                    .get(&named)
                                    .filter(|shape| !shape.is_empty() && when_choice_arrays())
                                {
                                    let mut elements = Vec::new();
                                    expand_here(&equation.rhs, &HashMap::new())?
                                        .flatten_into(&mut elements);
                                    let places = index_tuples(shape);
                                    if elements.len() != places.len() {
                                        return Err(format!(
                                            "`{named}` is given {} value(s) by an `if` at an \
                                             event and holds {}",
                                            elements.len(),
                                            places.len()
                                        ));
                                    }
                                    for (indices, one) in places.into_iter().zip(elements) {
                                        given.push((element_name(&named, &indices), one));
                                    }
                                    continue;
                                }
                                given.push((named, resolve_here(&equation.rhs)?));
                            }
                            let condition = condition.map(resolve_here).transpose()?;
                            branches.push((condition, given));
                        }
                        for target in targets {
                            // Built from the last branch back, so the
                            // conditions are tested in the order they
                            // were written.
                            let mut value =
                                Expr::Call("pre".to_string(), vec![Expr::Ref(target.clone())]);
                            for (condition, given) in branches.iter().rev() {
                                let Some(chosen) = given.iter().find(|(name, _)| name == &target)
                                else {
                                    continue;
                                };
                                value = match condition {
                                    None => chosen.1.clone(),
                                    Some(condition) => Expr::If(
                                        std::sync::Arc::new(condition.clone()),
                                        std::sync::Arc::new(chosen.1.clone()),
                                        std::sync::Arc::new(value),
                                    ),
                                };
                            }
                            actions.push(WhenAction::Assign(target, value));
                        }
                    }
                    // `for i in 1:n loop k[i] = ...; end for;` at an
                    // event: the loop is unrolled the way one among
                    // the equations is, and each round's equation
                    // becomes an assignment of its own. It is unrolled
                    // into the equations and taken straight back out,
                    // there being one unroller and no reason for two.
                    WhenAction::Loop(loop_eq) => {
                        let boundary = acc.equations.len();
                        let drawn = acc.connects.len();
                        unroll(
                            loop_eq,
                            &HashMap::new(),
                            local_consts,
                            prefix,
                            outers,
                            sizes_here,
                            records_here,
                            registry,
                            scope,
                            imports,
                            acc,
                        )?;
                        if acc.connects.len() != drawn {
                            return Err("a loop inside `when` assigns variables, one per round; \
                                        a connection is drawn once and for all, not at an event"
                                .to_string());
                        }
                        for round in acc.equations.drain(boundary..).collect::<Vec<_>>() {
                            let Expr::Ref(target) = round.lhs else {
                                return Err(
                                    "a loop inside `when` assigns variables, one per round"
                                        .to_string(),
                                );
                            };
                            actions.push(WhenAction::Assign(target, round.rhs));
                        }
                    }
                    // `(a, b) = f(x)` at an event: the call is inlined
                    // once per output, and each target gets an
                    // assignment of its own. A skipped slot costs its
                    // output nothing, since it is never used.
                    WhenAction::TupleAssign(targets, value) => {
                        // Not through `resolve_here`: that would inline
                        // the call into the one value an expression can
                        // carry, and what is wanted here is the call
                        // itself, to be inlined once per target.
                        let value =
                            substitute_class_constants(value, registry, scope, imports, shadow);
                        let value = prefix_expr(&value, prefix, outers);
                        let Expr::Call(name, raw_args) = &value else {
                            return Err(
                                "the right side of a tuple inside `when` must be a function call"
                                    .to_string(),
                            );
                        };
                        let function = lookup(registry, name, scope, imports)
                            .filter(|c| c.kind == ClassKind::Function)
                            .ok_or_else(|| {
                                format!("`{name}` is not a function, so it cannot fill a tuple")
                            })?;
                        let shapes = Shapes {
                            sizes: sizes_here,
                            loop_vars: &no_loop_vars,
                            consts: local_consts,
                            records: records_here,
                        };
                        let values = raw_args
                            .iter()
                            .map(|arg| expand(arg, &shapes, registry, scope, imports, 0))
                            .collect::<Result<Vec<_>, String>>()?;
                        let argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
                        let arguments: Vec<Expr> =
                            values.into_iter().map(|value| value.into_expr()).collect();
                        let asked =
                            inlining::AskedAs::of_a_tuple(name, function, registry, scope, imports);
                        let attempt = inlining::inline_function_outputs(
                            function,
                            &arguments,
                            &argument_shapes,
                            local_consts,
                            registry,
                            0,
                        );
                        // A body nothing could write out is walked by
                        // the run instead, and a tuple takes what it
                        // answers with the way an expression does:
                        // `f(...)[k]` for the k-th output. The table
                        // sources of the library are here - a `while`
                        // hunting the next row of a table cannot be
                        // unrolled, because which row is next is what
                        // the run decides.
                        let outputs = match attempt {
                            Ok(outputs) => outputs,
                            Err(why)
                                if (why.starts_with(algorithms::UNDECIDABLE_LOOP)
                                    || why.contains(algorithms::NO_BOTTOM)
                                    || why.contains(algorithms::UNDECIDABLE_LEAVING))
                                    && carried::walkable(function, registry).is_ok()
                                    && inlining::carried_by_the_run(&arguments) =>
                            {
                                super::names::stands_for_the_run(name, scope);
                                super::names::stands_for_the_run(&function.name, scope);
                                // By the name the registry knows it: the run looks a
                                // body up by its full path, and what was written here
                                // is whatever the call site spelled.
                                let standing = inlining::standing_for_a_tuple(
                                    function, &arguments, registry, scope,
                                )?;
                                inlining::walked_outputs(function, registry, &standing)
                            }
                            Err(why) => inlining::outputs_of_the_road_taken(
                                why, function, &arguments, registry, scope,
                            )?,
                        };
                        drop(asked);
                        if outputs.len() < targets.len() {
                            return Err(format!(
                                "`{name}` has {} output(s) and the tuple asks for {}",
                                outputs.len(),
                                targets.len()
                            ));
                        }
                        for (target, (_, worth)) in targets.iter().zip(outputs) {
                            let Some(target) = target else { continue };
                            let target = flat_name(target, prefix, outers);
                            // An output of several numbers lands on
                            // several names: a generator answers with
                            // the state it moved to, and the model
                            // holds one number per name.
                            let placed = expand(
                                &Expr::Ref(target.clone()),
                                &shapes,
                                registry,
                                scope,
                                imports,
                                0,
                            )?;
                            let (mut names, mut worths) = (Vec::new(), Vec::new());
                            placed.flatten_into(&mut names);
                            expand(&worth, &shapes, registry, scope, imports, 0)?
                                .flatten_into(&mut worths);
                            if names.len() != worths.len() {
                                return Err(format!(
                                    "`{target}` is {} name(s) and what it is given at the \
                                     event is {} value(s)",
                                    names.len(),
                                    worths.len()
                                ));
                            }
                            for (name, worth) in names.into_iter().zip(worths) {
                                let Expr::Ref(name) = name else {
                                    return Err(format!(
                                        "`{target}` is not a name an event can assign"
                                    ));
                                };
                                actions.push(WhenAction::Assign(name, worth));
                            }
                        }
                    }
                }
            }
            for condition in when_conditions(&branch.condition, &expand_here)? {
                branches.push(WhenBranch {
                    condition,
                    actions: actions.clone(),
                });
            }
        }
        acc.when_clauses.push(WhenClause {
            branches,
            origin: acc.origin.clone(),
        });
    }

    Ok(())
}

/// Everything the class states rather than declares: its equations,
/// the `if` branches and `when` clauses among them, the values of its
/// record-valued declarations, its connections and its algorithm
/// sections.
///
/// Moved out of `instantiate` unchanged.
#[expect(clippy::too_many_arguments)]
pub(super) fn flatten_equations(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    env: &Env,
    acc: &mut Flat,
    depth: usize,
    imports: &[(String, String)],
    shadow: &[&str],
    outers: &HashMap<String, String>,
    sizes: &HashMap<String, Vec<i64>>,
    sizes_here: &HashMap<String, Vec<i64>>,
    local_consts: &HashMap<String, f64>,
    records_here: &HashMap<String, String>,
    record_values: &[(String, Expr, bool)],
    broke_something: &mut [bool],
) -> Result<(), String> {
    let scope = class.name.as_str();
    let broken = env.broken;
    // An instance below an array of models is filed by the walk that
    // built it, under the path it sits at - `mediums[1].state`. The
    // class writing the equation never descends through the subscript
    // itself, so its own table does not hold that name, and an
    // equation between such a state and one the class declared reads
    // as an equation between a record and a bare name.
    let records_all: HashMap<String, String> = {
        // Only the names this class's own walk cannot reach: a record
        // that sits below a subscript, where the walk down stopped at
        // the array. Every other name the class knows for itself, and
        // taking the wider table whole would let an entry another
        // descent filed under the interface's empty record outrank
        // the one this class resolved.
        let mut all: HashMap<String, String> = acc
            .records
            .iter()
            .filter(|(path, _)| path.contains("].") && path.starts_with(prefix))
            .map(|(path, of)| (path.clone(), of.clone()))
            .collect();
        all.extend(records_here.iter().map(|(k, v)| (k.clone(), v.clone())));
        all
    };
    let records_here = &records_all;
    // In view while the bodies these equations call are worked out: a
    // function handed one of these records reads its argument under
    // the caller's own spelling, and only this table says that the
    // spelling names a record.
    let _records = statements::Records::in_view(records_here);
    // Equations: arrays expanded, subscripts resolved, calls inlined.
    let expand_here = |expr: &Expr, loop_vars: &HashMap<String, f64>| -> Result<Value, String> {
        // An equation is the road where a medium's constant found by
        // walking outwards keeps its unit as a name of the flat model.
        let expr = {
            let _road = constants::EquationRoad::now();
            substitute_class_constants(expr, registry, scope, imports, shadow)
        };
        let expr = prefix_expr(&expr, prefix, outers);
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars,
            consts: local_consts,
            records: records_here,
        };
        // And where a body's local keeps its unit as a name.
        let value = {
            let _road = constants::BodyRoad::now();
            expand(&expr, &shapes, registry, scope, imports, 0)?
        };
        records_written_out(value, &shapes, registry, &|e| {
            expand(e, &shapes, registry, scope, imports, 0)
        })
    };
    // A record equated with a record of another class is matched by the
    // names of the fields. The classes are asked for only where both
    // sides came out as lists, so an equation of numbers costs nothing.
    let by_name = |left: &Expr, right: &Expr, lhs: &Value, rhs: Value| -> Result<Value, String> {
        if !matches!((lhs, &rhs), (Value::Array(_), Value::Array(_))) {
            return Ok(rhs);
        }
        let no_loop_vars = HashMap::new();
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars: &no_loop_vars,
            consts: local_consts,
            records: records_here,
        };
        let of = |side: &Expr| {
            given_record_of(
                &prefix_expr(side, prefix, outers),
                &shapes,
                registry,
                scope,
                imports,
            )
        };
        match of(left).and_then(|to| Some((to, of(right)?))) {
            Some((to, from)) => value_by_name(registry, &to, &from, lhs, rhs),
            None => Ok(rhs),
        }
    };
    // What has to come to one value - a condition, what a `when` gives
    // a variable - still goes through the array layer to get there:
    // `min({pre(y), u, pre(u)})` is one value made out of three, and
    // only the array layer knows how to read it.
    let resolve_here =
        |expr: &Expr| -> Result<Expr, String> { expand_here(expr, &HashMap::new())?.scalar() };
    let no_loop_vars = HashMap::new();
    // A record-valued variable's value, said now that both sides can
    // be written out as fields. It is an equation because that is what
    // a variable's declaration value is: `Complex vs[m] = plug.pin.v`
    // holds for the whole run.
    // A modifier arrives written in the terms of the class that
    // supplied it - `Shape s(R = mine)` names a record of the class
    // holding `s` - so those have to be in view as well as this
    // class's own. It is put together only where there is a record
    // value to say it of, since every class would otherwise pay for a
    // copy of every record the model holds.
    let records_wider = record_values
        .iter()
        .any(|(_, _, prefixed)| *prefixed)
        .then(|| {
            let mut all = acc.records.clone();
            all.extend(records_here.iter().map(|(k, v)| (k.clone(), v.clone())));
            all
        });
    for (name, value, prefixed) in record_values {
        let lhs = expand_here(&Expr::Ref(name.clone()), &no_loop_vars)?;
        let rhs = match prefixed {
            // A modifier arrives already written in the terms of the
            // class that supplied it.
            true => {
                let shapes = Shapes {
                    sizes: sizes_here,
                    loop_vars: &no_loop_vars,
                    consts: local_consts,
                    records: records_wider.as_ref().unwrap_or(records_here),
                };
                let worked = expand(value, &shapes, registry, scope, imports, 0)?;
                let worked = records_written_out(worked, &shapes, registry, &|e| {
                    expand(e, &shapes, registry, scope, imports, 0)
                })?;
                let to = shapes
                    .records
                    .get(&flat_name(name, prefix, outers))
                    .cloned();
                let from = given_record_of(value, &shapes, registry, scope, imports);
                match to.zip(from) {
                    Some((to, from)) => value_by_name(registry, &to, &from, &lhs, worked)?,
                    None => worked,
                }
            }
            false => {
                let worked = expand_here(value, &no_loop_vars)?;
                by_name(&Expr::Ref(name.clone()), value, &lhs, worked)?
            }
        };
        // Where the value cannot be written out as fields - a record
        // named in a class this one knows nothing about - the two
        // sides do not line up, and the value is left where it was
        // rather than half-applied. That is what this compiler did
        // with every record value until now, so nothing is lost by
        // leaving it there.
        let held = acc.equations.len();
        if push_equations(&lhs, &rhs, acc).is_err() {
            acc.equations.truncate(held);
        }
    }
    // `(r, a, b, ku) = lowPass(cr, c0, c1, f_cut)`: one call fills
    // several targets, and a skipped slot costs its output nothing
    // since the expression is never used. A tuple may stand at the top
    // of a class or inside a branch the compiler settles, and it is
    // read the same way in both.
    let tuple_equation = |equation: &EquationItem, acc: &mut Flat| -> Result<bool, String> {
        one_tuple_equation(
            equation,
            acc,
            class,
            registry,
            scope,
            prefix,
            imports,
            shadow,
            outers,
            sizes_here,
            local_consts,
            records_here,
            &expand_here,
        )
    };
    for equation in &class.equations {
        // `(a, , c) = f(...)`: one call fills several targets. The
        // call is inlined once per output; a skipped slot costs its
        // computation nothing, since the expression is never used.
        if tuple_equation(equation, acc)? {
            continue;
        }
        let lhs = expand_here(&equation.lhs, &no_loop_vars)?;
        let rhs = expand_here(&equation.rhs, &no_loop_vars)?;
        let rhs = by_name(&equation.lhs, &equation.rhs, &lhs, rhs)?;
        push_equations(&lhs, &rhs, acc)?;
    }

    for (condition, message) in &class.asserts {
        // A check may be written over arrays - `assert(length(n) >
        // 0, ...)` of an axis of three - so it goes through the array
        // layer like an equation, and what comes out is the one truth
        // it has to be.
        let condition = expand_here(condition, &no_loop_vars)?.scalar()?;
        acc.asserts.push((condition, message.clone()));
    }

    // The arrows of a state machine name instances of this class, so
    // they carry its prefix like everything else.
    for transition in &class.transitions {
        acc.transitions.push(Transition {
            from: flat_name(&transition.from, prefix, outers),
            to: flat_name(&transition.to, prefix, outers),
            condition: resolve_here(&transition.condition)?,
            reset: transition.reset,
            immediate: transition.immediate,
            synchronize: transition.synchronize,
            priority: transition.priority,
        });
    }
    if let Some(state) = &class.initial_state {
        acc.initial_states.push(flat_name(state, prefix, outers));
    }
    // The same where the tuple stands in a branch the run chooses or
    // among the initial equations, which are not pushed from here.
    let tuple_here = |targets: &[Option<Expr>], call: &Expr| {
        let call = substitute_class_constants(call, registry, scope, imports, shadow);
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars: &no_loop_vars,
            consts: local_consts,
            records: records_here,
        };
        tuple_sides(
            targets,
            &prefix_expr(&call, prefix, outers),
            &shapes,
            registry,
            scope,
            imports,
            &|target| expand_here(target, &no_loop_vars),
        )
    };
    for equation in &class.initial_equations {
        if let Some(targets) = targets_below(equation) {
            let boundary = acc.equations.len();
            for (lhs, rhs) in tuple_here(targets, &equation.rhs)? {
                push_equations(&lhs, &rhs, acc)?;
            }
            let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
            acc.initial_equations.extend(written);
            continue;
        }
        let (lhs, rhs) = (
            expand_here(&equation.lhs, &no_loop_vars)?,
            expand_here(&equation.rhs, &no_loop_vars)?,
        );
        let rhs = by_name(&equation.lhs, &equation.rhs, &lhs, rhs)?;
        let (mut left, mut right) = (Vec::new(), Vec::new());
        lhs.flatten_into(&mut left);
        rhs.flatten_into(&mut right);
        if left.len() != right.len() {
            return Err("an initial equation between shapes that do not match".to_string());
        }
        for (lhs, rhs) in left.into_iter().zip(right) {
            acc.initial_equations.push(EquationItem {
                lhs,
                rhs,
                origin: acc.origin.clone(),
            });
        }
    }

    // The `algorithm` and `initial algorithm` sections, executed
    // symbolically into equations.
    run_algorithm_sections(
        registry,
        class,
        prefix,
        acc,
        depth,
        imports,
        outers,
        sizes,
        local_consts,
        &expand_here,
    )?;

    // A call written among the equations takes nothing back from what
    // it calls, so what it is there for is the checks the body makes.
    // They become the model's, carrying this instance's prefix like
    // everything else it says.
    let take_checks = |call: &Expr, acc: &mut Flat| -> Result<(), String> {
        let call = substitute_class_constants(call, registry, scope, imports, shadow);
        let call = prefix_expr(&call, prefix, outers);
        let Expr::Call(name, args) = &call else {
            return Err("a line of an equation section that is not an equation is a call".into());
        };
        let called = lookup(registry, name, scope, imports)
            .filter(|c| c.kind == ClassKind::Function)
            .ok_or_else(|| format!("`{name}` is not a function"))?;
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars: &no_loop_vars,
            consts: local_consts,
            records: records_here,
        };
        let values = args
            .iter()
            .map(|arg| expand(arg, &shapes, registry, scope, imports, 0))
            .collect::<Result<Vec<_>, String>>()?;
        let argument_shapes: Vec<Vec<i64>> = values.iter().map(shape_i64).collect();
        let arguments: Vec<Expr> = values.into_iter().map(|value| value.into_expr()).collect();
        let checks = inlining::inline_function_checks(
            called,
            &arguments,
            &argument_shapes,
            local_consts,
            registry,
            0,
        )?;
        acc.asserts.extend(checks);
        Ok(())
    };
    for call in &class.calls {
        take_checks(call, acc)?;
    }

    // `for` equations are unrolled: the loop variable is a constant.
    for loop_eq in &class.for_equations {
        let boundary = acc.equations.len();
        unroll(
            loop_eq,
            &HashMap::new(),
            local_consts,
            prefix,
            outers,
            sizes_here,
            records_here,
            registry,
            scope,
            imports,
            acc,
        )?;
        if loop_eq.initial && !initial_loops_run() {
            let written: Vec<EquationItem> = acc.equations.drain(boundary..).collect();
            acc.initial_equations.extend(written);
        }
    }

    // What a branch the compiler picked says about events joins what
    // the class says outright: `if use_reset then when reset then
    // reinit(y, y_start); end when; end if;` is how the standard
    // library gives a block a reset it can be built without.
    // What the pass before this one gathered about the connections:
    // the roots of the overconstrained graph, and how many `connect`
    // equations named each port. `answered` is what says a pass has
    // been made - a model with no overconstrained loop has no roots in
    // earnest, so emptiness says nothing.
    let known_roots = acc.roots.clone();
    let known_rooted = acc.rooted.clone();
    let known_counts = acc.counts.clone();
    let answered = acc.answered;
    let mut whens_from_branches: Vec<&WhenClause> = Vec::new();
    let mut graph_from_branches: Vec<&GraphClause> = Vec::new();
    // `if` equations: the branch that holds contributes its equations,
    // the others contribute nothing. Conditions are structural, so they
    // must be constant at compile time.
    flatten_if_equations(
        class,
        acc,
        registry,
        scope,
        prefix,
        imports,
        outers,
        sizes_here,
        local_consts,
        records_here,
        &expand_here,
        &resolve_here,
        &take_checks,
        &tuple_equation,
        &tuple_here,
        &Graph {
            known_roots: &known_roots,
            known_rooted: &known_rooted,
            known_counts: &known_counts,
            answered,
        },
        &mut whens_from_branches,
        &mut graph_from_branches,
    )?;

    // What the class says about the overconstrained graph, and what
    // the branches the compiler picked said about it.
    for clause in class
        .connection_graph
        .iter()
        .chain(graph_from_branches.iter().copied())
    {
        acc.connection_graph.push(match clause {
            GraphClause::Root(node) => GraphClause::Root(flat_name(node, prefix, outers)),
            GraphClause::PotentialRoot(node, priority) => {
                GraphClause::PotentialRoot(flat_name(node, prefix, outers), *priority)
            }
            GraphClause::Branch(a, b) => {
                GraphClause::Branch(flat_name(a, prefix, outers), flat_name(b, prefix, outers))
            }
        });
    }

    flatten_when_clauses(
        class,
        acc,
        registry,
        scope,
        prefix,
        imports,
        shadow,
        outers,
        sizes_here,
        local_consts,
        records_here,
        &expand_here,
        &resolve_here,
        &take_checks,
        &whens_from_branches,
    )?;
    // A connection to a component that a condition left out goes with
    // it: this is how the standard library switches a support flange
    // between an external connector and an internal ground.
    for (a, b) in &class.connects {
        // `break connect(a, b)` drops this exact connection, in either
        // order, before it becomes a set.
        let (na, nb) = (connect_side_name(a), connect_side_name(b));
        if let Some(index) = broken.iter().position(|item| {
            matches!(item, Deselect::Connection(x, y)
                if (Some(x) == na.as_ref() && Some(y) == nb.as_ref())
                    || (Some(x) == nb.as_ref() && Some(y) == na.as_ref()))
        }) {
            broke_something[index] = true;
            continue;
        }
        let shapes = Shapes {
            sizes: sizes_here,
            loop_vars: &no_loop_vars,
            consts: local_consts,
            records: no_records(),
        };
        push_connects(a, b, &shapes, prefix, outers, registry, scope, imports, acc)?;
    }

    Ok(())
}

/// Whether a condition asks the connections a question.
///
/// `Connections.isRoot(frame_a.R)` and `Connections.rooted(...)` are
/// answered from the roots the graph was broken open at, and
/// `cardinality(port)` from how many `connect` equations named the
/// port. Both are gathered by building the model, so until one pass
/// has been made there is nothing to answer with.
pub(super) fn asks_the_connections(condition: &Expr) -> bool {
    let mut found = false;
    walk_calls(condition, &mut |name| {
        if name == "Connections.isRoot" || name == "Connections.rooted" || name == "cardinality" {
            found = true;
        }
    });
    found
}

/// Whether an `if` equation asks the connections a question.
pub(super) fn asks_the_graph(if_equation: &IfEquation) -> bool {
    if_equation
        .branches
        .iter()
        .any(|branch| branch.condition.as_ref().is_some_and(asks_the_connections))
}

/// The graph clauses an `if` asking the graph takes whatever the graph
/// answers, where that is one list.
///
/// Every question the conditions put to the graph is given each answer
/// in turn, the rest of each condition is settled as usual, and the
/// branch taken is read off. Where every way of answering takes the
/// same clauses, those are what the `if` says about the graph, and
/// the graph can be drawn with them before anything is asked of it.
/// Where the answers disagree, or something other than the graph
/// leaves a condition open, there is no such list and nothing is
/// taken: a clause drawn on a guess is a wrong graph.
fn graph_whatever_answered<'b>(
    if_equation: &'b IfEquation,
    settle: &dyn Fn(&Expr) -> Option<f64>,
) -> Option<Vec<&'b GraphClause>> {
    let mut questions: Vec<Expr> = Vec::new();
    for branch in &if_equation.branches {
        if let Some(condition) = &branch.condition {
            condition.for_each(&mut |expr| {
                if let Expr::Call(name, _) = expr {
                    if (name == "Connections.isRoot" || name == "Connections.rooted")
                        && !questions.contains(expr)
                    {
                        questions.push(expr.clone());
                    }
                }
            });
        }
    }
    // Each question doubles the ways of answering; a joint asks one
    // or two, and a chain asking more is not one to guess about.
    if questions.is_empty() || questions.len() > 4 {
        return None;
    }
    let mut taken: Option<Vec<&GraphClause>> = None;
    for answers in 0..(1u32 << questions.len()) {
        let answer = |expr: &Expr| -> Option<Expr> {
            let at = questions.iter().position(|q| q == expr)?;
            Some(Expr::Bool(answers & (1 << at) != 0))
        };
        let mut chosen = None;
        for branch in &if_equation.branches {
            let Some(condition) = &branch.condition else {
                chosen = Some(branch);
                break;
            };
            if settle(&answered_with(condition, &answer))? != 0.0 {
                chosen = Some(branch);
                break;
            }
        }
        let clauses: Vec<&GraphClause> = chosen.map_or_else(Vec::new, |b| b.graph.iter().collect());
        match &taken {
            None => taken = Some(clauses),
            Some(before) if *before == clauses => {}
            Some(_) => return None,
        }
    }
    taken
}

/// A condition with every question the graph is asked replaced by the
/// answer `answer` gives for it.
fn answered_with(expr: &Expr, answer: &dyn Fn(&Expr) -> Option<Expr>) -> Expr {
    if let Some(told) = answer(expr) {
        return told;
    }
    expr.map_children(&mut |child| answered_with(child, answer))
}

/// A value worked out in the world a `when` body was entered with,
/// written so that it still says that when the actions are carried out
/// one after another: every name the body assigns is read as `pre` of
/// itself. A `pre` already written is left as it stands.
fn as_entered(value: &Expr, entered: &HashSet<&str>) -> Expr {
    match value {
        Expr::Ref(name) if entered.contains(name.as_str()) => {
            Expr::Call("pre".to_string(), vec![value.clone()])
        }
        Expr::Call(name, _) if name == "pre" => value.clone(),
        _ => value.map_children(&mut |child| as_entered(child, entered)),
    }
}

/// `OXIDELICA_WHEN_READS_IN_ORDER=1` leaves the names a `when` body
/// assigns bare in the values it hands out, as before, so that one
/// binary can be measured both ways.
fn when_reads_in_order() -> bool {
    std::env::var_os("OXIDELICA_WHEN_READS_IN_ORDER").is_some()
}

/// The conditions a `when` branch stands for once its condition is
/// flattened.
///
/// `when pre_reset then` over `Boolean pre_reset[nReset]` fires when
/// any element becomes true - the same as `when {c1, c2}`, which the
/// parser already splits into a branch apiece. A vector written as a
/// name only shows its length here, after flattening, and was refused
/// for being an array where one condition was wanted: every radio
/// button of the state graphs and the controlled tanks met it.
fn when_conditions(condition: &Expr, expand_here: &ExpandHere<'_>) -> Result<Vec<Expr>, String> {
    let value = expand_here(condition, &HashMap::new())?;
    // Only a vector written as a name: a range or a list of numbers in
    // that seat is not a set of conditions, and stays refused.
    if std::env::var_os("OXIDELICA_NO_WHEN_VECTORS").is_some() || !matches!(condition, Expr::Ref(_))
    {
        return Ok(vec![value.scalar()?]);
    }
    let mut conditions = Vec::new();
    value.flatten_into(&mut conditions);
    match conditions.is_empty() {
        true => Ok(vec![value.scalar()?]),
        false => Ok(conditions),
    }
}

/// Whether a loop written in an `initial equation` section is read as
/// a running one, as it was before. `OXIDELICA_INITIAL_LOOPS_RUN` keeps
/// the old reading, so that one binary gives both numbers.
fn initial_loops_run() -> bool {
    std::env::var_os("OXIDELICA_INITIAL_LOOPS_RUN").is_some()
}

/// Whether an array given by an `if` at an event is taken apart into
/// its elements. `OXIDELICA_NO_WHEN_CHOICE_ARRAYS` keeps it whole, as
/// before, so that one binary can be measured both ways.
fn when_choice_arrays() -> bool {
    std::env::var_os("OXIDELICA_NO_WHEN_CHOICE_ARRAYS").is_none()
}

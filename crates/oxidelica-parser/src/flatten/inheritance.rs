//! What a class takes from the classes above it: its bases, the
//! declarations they hand down, and the redeclarations that replace
//! them on the way.
//!
//! Carved out of `instantiate` unchanged, so that the walk itself
//! reads as a walk.

use super::*;

/// What a class written `redeclare X extends Name` extends: the `Name`
/// that a base of the class enclosing it declared.
///
/// Looking the name up the ordinary way finds the class doing the
/// redeclaring, since that is what it is called; what is wanted is the
/// one it replaces, and that lives in a base of the class it is
/// written in.
pub(super) fn inherited_class<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &ClassDef,
    wanted: &str,
    depth: usize,
) -> Option<&'a ClassDef> {
    if depth > MAX_DEPTH {
        return None;
    }
    let (enclosing, _) = class.name.rsplit_once('.')?;
    let owner = registry.get(enclosing)?;
    from_bases(registry, owner, wanted, &class.name, depth)
}

/// The class of a name declared by a base of `owner`, or by a base of
/// one of those, skipping the class that is asking.
fn from_bases<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    owner: &ClassDef,
    wanted: &str,
    asking: &str,
    depth: usize,
) -> Option<&'a ClassDef> {
    if depth > MAX_DEPTH {
        return None;
    }
    for extend in &owner.extends {
        let Some(base) = lookup(registry, &extend.base, &owner.name, &owner.imports) else {
            continue;
        };
        if let Some(found) =
            lookup(registry, wanted, &base.name, &base.imports).filter(|found| found.name != asking)
        {
            return Some(found);
        }
        if let Some(found) = from_bases(registry, base, wanted, asking, depth + 1) {
            return Some(found);
        }
    }
    None
}

/// The parameters and constants a class inherits, each with what the
/// `extends` clause that brought it said about its value.
///
/// A dimension may be written on one of them - `extends TwoPlug` brings
/// `m`, and `parameter Voltage V[m]` is written with it - so they have
/// to be worth a number here, before the dimensions are counted.
pub(super) fn inherited_parameters(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
) -> Vec<(Component, Option<Expr>)> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    for extend in &class.extends {
        // A `redeclare function extends f` names its base by the name
        // it has itself, and that base belongs to the enclosing class:
        // looked for from inside, the search finds this very class and
        // walks in a circle. Where that happens there is no base.
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        }
        .filter(|found| found.name != class.name);
        let Some(base) = base else {
            continue;
        };
        for component in &base.components {
            if !matches!(
                component.variability,
                Variability::Parameter | Variability::Constant
            ) {
                continue;
            }
            let said = extend
                .modifiers
                .iter()
                .find(|(name, _)| name == &component.name)
                .map(|(_, value)| value.clone());
            out.push((component.clone(), said));
        }
        out.extend(inherited_parameters(registry, base, depth + 1));
    }
    out
}

/// Whether `candidate` is `target` or extends it, directly or not.
pub(super) fn extends_class(
    registry: &HashMap<&str, &ClassDef>,
    candidate: &str,
    target: &str,
    depth: usize,
) -> bool {
    if candidate == target {
        return true;
    }
    if depth > MAX_DEPTH {
        return false;
    }
    let Some(class) = registry.get(candidate) else {
        return false;
    };
    let scope = class.name.as_str();
    class.extends.iter().any(|extend| {
        lookup(registry, &extend.base, scope, &class.imports)
            .is_some_and(|base| extends_class(registry, &base.name, target, depth + 1))
    })
}

/// Prepare a redeclaration for use further down: its type is resolved in
/// the scope where the redeclaration is written, and its modifier
/// expressions are prefixed with the instance path they belong to.
/// `handed` says what the names in view already stand for. A class
/// handing its own replaceable package on - `Port one(redeclare package
/// Medium = Medium)`, which is how every fluid component passes the
/// medium to its ports - names the package by the name it has here, and
/// here it has already been replaced. Looked up among the class's own
/// imports the name is still the interface, so the child was handed the
/// interface and read its constants: a medium carrying no trace
/// substances, and a connector sized by that count a run of nothing.
pub(super) fn qualify_redeclare(
    redeclare: &Redeclare,
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    prefix: &str,
    outers: &HashMap<String, String>,
    handed: &[(String, String)],
) -> Result<Redeclare, String> {
    let scope = class.name.as_str();
    let class_imports: Vec<(String, String)> = handed
        .iter()
        .cloned()
        .chain(class.imports.iter().cloned())
        .collect();
    // A predefined type is a name no class carries.
    let predefined = !redeclare.class_level
        && matches!(
            redeclare.type_name.as_str(),
            "Real" | "Integer" | "Boolean" | "String"
        );
    let target = match lookup(registry, &redeclare.type_name, scope, &class_imports) {
        Some(target) => target.name.clone(),
        None if predefined => redeclare.type_name.clone(),
        None => {
            return Err(format!(
                "unknown type `{}` in the redeclaration of `{}`",
                redeclare.type_name, redeclare.name
            ))
        }
    };
    let through = registry
        .get(target.as_str())
        .and_then(|found| {
            super::inlining::reached_through(
                &redeclare.type_name,
                found,
                registry,
                scope,
                &class_imports,
            )
        })
        .or_else(|| redeclare.through.clone());
    let mut modifiers: Vec<(String, Expr)> = redeclare
        .modifiers
        .iter()
        .map(|(n, e)| {
            let e = substitute_class_constants(e, registry, scope, &class_imports, &[]);
            (n.clone(), prefix_expr(&e, prefix, outers))
        })
        .collect();
    // A component redeclared to a short class with a modification -
    // `model G3 = G(k = 3)` then `redeclare G3 g` - resolves to `G`,
    // and what the alias wrote was lost on the way: the run gave the
    // number of `G`. Only literal values are carried, since a value
    // naming something means it in the terms of the class that wrote
    // the alias, and this point has no prefix for that class. What
    // the redeclaration wrote itself is more local and wins.
    if !redeclare.class_level
        && !redeclare.type_name.contains('.')
        && std::env::var_os("OXIDELICA_NO_ALIAS_REDECLARE_MODS").is_none()
    {
        fn literal(e: &Expr) -> bool {
            match e {
                Expr::Number(_) | Expr::Bool(_) | Expr::Str(_) => true,
                Expr::Neg(inner) => literal(inner),
                _ => false,
            }
        }
        let mut holder = Some(scope);
        while let Some(at) = holder {
            if let Some(alias) = registry.get(at).and_then(|owner| {
                owner
                    .class_aliases
                    .iter()
                    .find(|a| a.name == redeclare.type_name && !a.redeclaration)
            }) {
                for (n, e) in &alias.modifiers {
                    if literal(e) && !modifiers.iter().any(|(known, _)| known == n) {
                        modifiers.push((n.clone(), e.clone()));
                    }
                }
                break;
            }
            holder = at.rsplit_once('.').map(|(up, _)| up);
        }
    }
    // What the replacement is given inside: what is written here first,
    // then what an alias of this instance wrote on its own target.
    let mut inside = redeclare
        .inside
        .iter()
        .map(|r| qualify_redeclare(r, registry, class, prefix, outers, handed))
        .collect::<Result<Vec<_>, _>>()?;
    inside.extend(super::statements::alias_redeclares_at(
        &redeclare.type_name,
        prefix,
    ));
    let constraint = match &redeclare.constraint {
        Some(held) => Some(Box::new(Constrained {
            class: match super::is_primitive(&held.class) {
                true => held.class.clone(),
                false => lookup(registry, &held.class, scope, &class_imports)
                    .ok_or_else(|| {
                        format!(
                            "unknown constraining class `{}` of `{}`",
                            held.class, redeclare.name
                        )
                    })?
                    .name
                    .clone(),
            },
            modifiers: held
                .modifiers
                .iter()
                .map(|(n, e)| {
                    let e = substitute_class_constants(e, registry, scope, &class_imports, &[]);
                    (n.clone(), prefix_expr(&e, prefix, outers))
                })
                .collect(),
            each_modifiers: held.each_modifiers.clone(),
            inside: held
                .inside
                .iter()
                .map(|r| qualify_redeclare(r, registry, class, prefix, outers, handed))
                .collect::<Result<_, _>>()?,
        })),
        None => None,
    };
    Ok(Redeclare {
        inside,
        constraint,
        dimensions: redeclare
            .dimensions
            .iter()
            .map(|length| {
                let of_a_type = matches!(length, Expr::Ref(name) if name == "Boolean"
                    || lookup(registry, name, scope, &class_imports)
                        .is_some_and(|found| !found.enumeration.is_empty()));
                if of_a_type || super::components::lengths_as_written() {
                    return length.clone();
                }
                let length =
                    substitute_class_constants(length, registry, scope, &class_imports, &[]);
                prefix_expr(&length, prefix, outers)
            })
            .collect(),
        replaceable: redeclare.replaceable,
        variability: redeclare.variability,
        causality: redeclare.causality,
        name: redeclare.name.clone(),
        type_name: target,
        through,
        class_level: redeclare.class_level,
        each_modifiers: redeclare.each_modifiers.clone(),
        modifiers,
    })
}

/// The redeclaration a name stands on, out of all that reach it: the
/// first, since what is written furthest out comes first. Those behind
/// it were redeclared again, which 7.3.3 allows only where each said
/// `redeclare replaceable`. One redeclaration may come by two roads,
/// so two of the same class are one.
/// `OXIDELICA_REDECLARES_UNHELD=1` asks nothing of those behind.
pub(super) fn redeclared_last<'a>(
    registry: &HashMap<&str, &ClassDef>,
    redeclares: &'a [Redeclare],
    wanted: impl Fn(&Redeclare) -> bool,
) -> Result<Option<std::borrow::Cow<'a, Redeclare>>, String> {
    let mut found = redeclares.iter().filter(|r| wanted(r));
    let Some(first) = found.next() else {
        return Ok(None);
    };
    match found.find(|r| !r.replaceable && r.type_name != first.type_name) {
        Some(held) if !super::restrictions::redeclares_unheld() => {
            return Err(format!(
                "`{}` is redeclared as `{}`, and was redeclared as `{}` before that \
             without `replaceable`, which leaves nothing to replace",
                first.name, first.type_name, held.type_name
            ))
        }
        _ => {}
    }
    // Every `constrainedby` on the way is one the last has to meet, and
    // what those clauses give it is given where it says nothing itself.
    // What a redeclared package is given is judged elsewhere.
    let mut stands = std::borrow::Cow::Borrowed(first);
    let of_a_package = registry
        .get(first.type_name.as_str())
        .is_some_and(|class| class.kind == ClassKind::Package);
    for held in redeclares.iter().filter(|r| wanted(r)) {
        let Some(constraint) = &held.constraint else {
            continue;
        };
        if !super::is_primitive(&constraint.class) && !super::is_primitive(&first.type_name) {
            meets_constraint(
                registry,
                &first.type_name,
                &constraint.class,
                &first.name,
                &first.modifiers,
            )?;
        }
        if of_a_package && held.type_name != first.type_name {
            if let Some(name) = super::constrained_packages::left_over(
                registry,
                &first.type_name,
                &constraint.modifiers,
            ) {
                return Err(super::scoping::not_given(
                    &first.type_name,
                    name,
                    &first.name,
                ));
            }
        }
        if held.type_name != first.type_name && !of_a_package {
            let stands = stands.to_mut();
            crate::parser::fill_in(
                constraint,
                &mut stands.modifiers,
                &mut stands.each_modifiers,
            );
            if first.class_level {
                crate::parser::fill_redeclares(&constraint.inside, &mut stands.inside);
            }
        }
    }
    Ok(Some(stands))
}

/// Give a component the prefixes its redeclaration wrote. Those it left
/// out stay as declared (7.3).
pub(super) fn take_prefixes(component: &mut Component, redeclare: &Redeclare) {
    component.variability = redeclare.variability.unwrap_or(component.variability);
    component.causality = redeclare.causality.unwrap_or(component.causality);
}

/// Check that a declaration may be replaced by a redeclaration: it must
/// be `replaceable`, and the new type must meet the `constrainedby`
/// interface where one is given.
pub(super) fn check_redeclare(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    component: &Component,
    redeclare: &Redeclare,
) -> Result<(), String> {
    if !component.replaceable {
        return Err(format!(
            "`{}` of `{}` is redeclared but not declared replaceable",
            component.name, class.name
        ));
    }
    if component.variability == Variability::Constant && !super::restrictions::redeclares_unheld() {
        return Err(format!(
            "`{}` of `{}` is a constant, and a constant is not redeclared",
            component.name, class.name
        ));
    }
    if let Some(why) = stands_in::variable_misfit(registry, class, component, redeclare) {
        return Err(format!(
            "`{}` cannot replace `{}`: it {why}",
            redeclare.type_name, component.name
        ));
    }
    let scope = class.name.as_str();
    let Some(constraint) = &component.constrained_by else {
        // Where none is written the declared type is the one to meet
        // (7.3.2).
        let declared = match stands_in::judged_by_members() {
            true => lookup(registry, &component.type_name, scope, &class.imports),
            false => None,
        };
        return match declared.and_then(|declared| {
            stands_in::misfit(registry, &redeclare.type_name, &declared.name, &[], &[])
        }) {
            Some(why) => Err(format!(
                "`{}` cannot replace `{}`: {why}",
                redeclare.type_name, component.name
            )),
            None => Ok(()),
        };
    };
    let constraint = lookup(registry, constraint, scope, &class.imports).ok_or_else(|| {
        format!(
            "unknown constraining class `{constraint}` of `{}`",
            component.name
        )
    })?;
    meets_constraint(
        registry,
        &redeclare.type_name,
        &constraint.name,
        &component.name,
        &[],
    )
}

/// Holds a replacement to the class written after `constrainedby`: it
/// extends that class, or declares what that class declares.
pub(super) fn meets_constraint(
    registry: &HashMap<&str, &ClassDef>,
    replacement: &str,
    constraint: &str,
    replaced: &str,
    given: &[(String, Expr)],
) -> Result<(), String> {
    if extends_class(registry, replacement, constraint, 0) {
        return Ok(());
    }
    let why = match stands_in::judged_by_members() {
        true => match stands_in::misfit(registry, replacement, constraint, given, &[]) {
            Some(why) => format!(", and {why}"),
            None => return Ok(()),
        },
        false => String::new(),
    };
    Err(format!(
        "`{replacement}` cannot replace `{replaced}`: it does not extend `{constraint}`{why}"
    ))
}

/// Holds a replacement of a class to the class it replaces, where no
/// `constrainedby` says otherwise.
pub(super) fn meets_replaced(
    registry: &HashMap<&str, &ClassDef>,
    redeclare: &Redeclare,
    replaced: &str,
    taken: &[(String, Expr)],
) -> Result<(), String> {
    if !stands_in::judged_by_members() {
        return Ok(());
    }
    match stands_in::misfit(
        registry,
        &redeclare.type_name,
        replaced,
        &redeclare.modifiers,
        taken,
    ) {
        Some(why) => Err(format!(
            "`{}` cannot replace `{}`: {why}",
            redeclare.type_name, redeclare.name
        )),
        None => Ok(()),
    }
}

/// Resolve a declared type down to a primitive: `type` aliases chain,
/// each contributing its attribute defaults, and an enumeration is
/// carried as an `Integer` holding the position of its literal.
pub(super) fn resolve_type(
    registry: &HashMap<&str, &ClassDef>,
    component: &mut Component,
    scope: &str,
    imports: &[(String, String)],
) {
    // A declaration typed by an alias writes its attributes the
    // modifier way - `Units.AngularVelocity w(start = w0)` parses into
    // modifiers, not into the attribute fields. They mean exactly what
    // the attribute form means, and they belong to the declaration, so
    // they take precedence over anything an alias contributes below.
    if lookup(registry, &component.type_name, scope, imports)
        .is_some_and(|class| class.alias_of.is_some() || !class.enumeration.is_empty())
    {
        component
            .modifiers
            .retain(|(name, value)| match name.as_str() {
                "start" => {
                    if component.start.is_none() {
                        component.start = Some(value.clone());
                    }
                    false
                }
                "fixed" => {
                    // A literal settles the flag; an expression is
                    // carried on the component and settled where the
                    // parameters are. `Av(fixed = CvData ==
                    // CvTypes.Av)` says the coefficient is given
                    // where the model chose to give it, and neither
                    // reading it as `false` nor dropping it says that:
                    // the first tells the initialisation to solve for
                    // a parameter that may well have a value, and the
                    // second loses the only line that knew.
                    if component.fixed.is_none() && component.fixed_expr.is_none() {
                        match value {
                            Expr::Bool(yes) => component.fixed = Some(*yes),
                            other => component.fixed_expr = Some(other.clone()),
                        }
                    }
                    false
                }
                "min" => {
                    if component.min.is_none() {
                        component.min = Some(value.clone());
                    }
                    false
                }
                "max" => {
                    if component.max.is_none() {
                        component.max = Some(value.clone());
                    }
                    false
                }
                "nominal" => {
                    if component.nominal.is_none() {
                        component.nominal = Some(value.clone());
                    }
                    false
                }
                "stateSelect" => {
                    if component.state_select.is_none() {
                        component.state_select = Some(value.clone());
                    }
                    false
                }
                _ => true,
            });
    }
    let mut scope = scope.to_string();
    let mut imports = imports.to_vec();
    let mut followed = false;
    for _ in 0..MAX_DEPTH {
        if is_primitive(&component.type_name) {
            return;
        }
        let Some(class) = lookup(registry, &component.type_name, &scope, &imports) else {
            return;
        };
        if !class.enumeration.is_empty() {
            component.type_name = "Integer".to_string();
            // An enumeration is carried as the position of its
            // literal, counted from one, and the language says a
            // declaration with nothing else said about it starts at
            // the first literal rather than at zero. Carrying it as
            // an `Integer` gives it `Integer`'s default of zero,
            // which is not a position any literal has: the logic
            // tables of `Electrical.Digital` are read at the value of
            // a signal, and a signal that stood at zero indexed off
            // the front of the table, where the chain of `if index ==
            // k` falls through to a value that is no number. Ten
            // models ran to the end filling their results with NaN
            // and were counted as having run.
            if component.start.is_none() {
                component.start = Some(Expr::Number(1.0));
            }
            return;
        }
        let Some((base, attributes)) = class.alias_of.clone() else {
            // The name a chain of aliases ends at was written in the
            // terms of whoever wrote the last one - `record
            // SalientInductance = Salient(...)` names a record beside
            // it - and whoever asked is somewhere else entirely. So
            // once an alias has been followed, what comes back is the
            // class's own full name. A name that was never an alias is
            // left as it was written, since the way it was reached -
            // an import through an encapsulated wall - may be the only
            // way there is.
            if followed {
                component.type_name = class.name.clone();
            }
            return;
        };
        followed = true;
        // `redeclare type extends T(start = 6) end T;` is built on the `T`
        // of a base (7.3.1), and by its name it found itself.
        let extended = (class.name.rsplit('.').next() == Some(base.as_str())
            && !extended_types_unread()
            && !modified_where_inherited(registry, class, &base))
        .then(|| inherited_class(registry, class, &base, 0))
        .flatten();
        let base = match extended {
            Some(found) => {
                // The long form keeps its unit among the attributes.
                if component.unit.is_none() {
                    component.unit = attributes.iter().find_map(|(name, value)| match value {
                        Expr::Str(unit) if name == "unit" => Some(unit.clone()),
                        _ => None,
                    });
                }
                found.name.clone()
            }
            None => base,
        };
        let written = std::mem::replace(&mut component.type_name, base);
        if component.start.is_none()
            && component.start_given_by_package.is_none()
            && type_starts_open()
        {
            component.start_given_by_package =
                start_given_to_type(registry, &written, &scope, &imports, &attributes);
        }
        // The bounds a package writes on a type through its extends
        // clause are the type's bounds as reached through that package,
        // the same as its start: `Water` says `AbsolutePressure(min =
        // 611.657)`, and reading the base type's zero instead is a
        // silent wrong value. Taken only where it settles to a number.
        // `OXIDELICA_NO_TYPE_BOUND_MOD=1` keeps the old reading.
        if type_bounds_open() {
            // A type written with a path is asked of the package the
            // path names. One written bare - `AbsolutePressure p` inside
            // a medium - is asked of the packages around the place it
            // was written, the nearest first, since that is where the
            // medium's own extends clause stands.
            let heads: Vec<String> = match written.rsplit_once('.') {
                Some((head, _)) => vec![head.to_string()],
                None => {
                    let mut around = Vec::new();
                    let mut at = scope.as_str();
                    while let Some((outer, _)) = at.rsplit_once('.') {
                        around.push(at.to_string());
                        at = outer;
                    }
                    // And of the packages the instances being built
                    // belong to, innermost first: a medium's
                    // `BaseProperties` declares `AbsolutePressure p`
                    // in the partial package, and the bounds are
                    // written by the medium that redeclared it, which
                    // the scope of the declaration cannot see.
                    if type_bounds_through_instance_open() {
                        BUILDING_PACKAGES.with(|held| {
                            for (_, package) in held.borrow().iter().rev() {
                                if !around.contains(package) {
                                    around.push(package.clone());
                                }
                            }
                        });
                    }
                    around
                }
            };
            let tail = written
                .rsplit_once('.')
                .map_or(written.as_str(), |(_, t)| t);
            // Not the nominal: it is where a Newton block begins an
            // unknown that has no start (compile.rs, the first guess),
            // so reading it moves the starts of every medium and is a
            // change of its own - `TestJunctionIdeal` begins its gas
            // temperature at 500 K from it and the root is no longer
            // bracketed. And not inside a function: a local's bounds
            // there are a check of the walk, and the incompressible
            // tables' `specificEnthalpyOfT` stopped being walked
            // (`Glycol47`) once its temperature was bounded.
            let in_function = registry
                .get(scope.as_str())
                .is_some_and(|class| matches!(class.kind, crate::ast::ClassKind::Function));
            if !in_function {
                for (attribute, field) in [("min", &mut component.min), ("max", &mut component.max)]
                {
                    if field.is_none() {
                        *field = heads.iter().find_map(|head| {
                            package_start(registry, head, tail, &scope, &imports, None, attribute)
                        });
                    }
                }
            }
        }
        // A type that is an array gives its dimensions to whatever is
        // declared with it, after that declaration's own: `Orientation
        // o[2]` with `type Orientation = Real[4]` is `[2, 4]`.
        component
            .dimensions
            .extend(class.alias_dimensions.iter().cloned());
        if component.unit.is_none() {
            component.unit = class.alias_unit.clone();
        }
        for (name, value) in attributes {
            match name.as_str() {
                "start" if component.start.is_none() => {
                    component.start = Some(value);
                    component.start_from_type = true;
                }
                // The same rule as the modifier road above, which
                // this used to contradict: reading an expression as
                // `false` is exactly the guess the comment there
                // warns against.
                "fixed" if component.fixed.is_none() && component.fixed_expr.is_none() => {
                    match value {
                        Expr::Bool(yes) => component.fixed = Some(yes),
                        other => component.fixed_expr = Some(other),
                    }
                }
                "min" if component.min.is_none() => component.min = Some(value),
                "max" if component.max.is_none() => component.max = Some(value),
                "nominal" if component.nominal.is_none() => component.nominal = Some(value),
                "stateSelect" if component.state_select.is_none() => {
                    component.state_select = Some(value)
                }
                _ => {}
            }
        }
        // The next alias in the chain resolves where it was written.
        scope = class.name.clone();
        imports = class.imports.clone();
    }
}

/// Whether a type's start is read where its package gives it.
/// `OXIDELICA_NO_TYPE_START_MOD=1` leaves the old reading, so that one
/// binary gives both numbers.
/// Whether a bare type's bounds are also asked of the packages of the
/// instances being built. `OXIDELICA_NO_TYPE_BOUND_INSTANCE=1` leaves
/// them to the scope of the declaration alone.
fn type_bounds_through_instance_open() -> bool {
    std::env::var("OXIDELICA_NO_TYPE_BOUND_INSTANCE").as_deref() != Ok("1")
}

/// Whether a type that extends the one it redeclares is left unread:
/// `OXIDELICA_EXTENDED_TYPES_UNREAD=1`, the old reading.
fn extended_types_unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_EXTENDED_TYPES_UNREAD").is_some())
}

/// Whether an `extends` of the class around writes on the element a
/// class of its body redeclares: the two may not be combined (7.3), and
/// what the clause wrote is not dropped in silence.
fn modified_where_inherited(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    name: &str,
) -> bool {
    class
        .name
        .rsplit_once('.')
        .and_then(|(around, _)| registry.get(around))
        .is_some_and(|around| {
            around
                .extends
                .iter()
                .flat_map(|extend| &extend.modifiers)
                .any(|(path, _)| path.split('.').next() == Some(name))
        })
}

/// The package holding a class being instantiated, for as long as it
/// is: what [`resolve_type`] asks a bare type's bounds of.
pub(super) struct BuildingPackage(bool);

impl BuildingPackage {
    pub(super) fn of(registry: &HashMap<&str, &ClassDef>, class: &ClassDef, prefix: &str) -> Self {
        // A base is built at the instance's own path, and the package
        // that speaks for the instance is the one of the class that
        // extends it: `WaterIF97_base.BaseProperties` and not the
        // `PartialMedium` its base was written in.
        if BUILDING_PACKAGES.with(|held| held.borrow().last().is_some_and(|(at, _)| at == prefix)) {
            return BuildingPackage(false);
        }
        let package = class
            .name
            .rsplit_once('.')
            .map(|(head, _)| head)
            .filter(|head| {
                registry
                    .get(head)
                    .is_some_and(|holder| holder.kind == ClassKind::Package)
            });
        match package {
            Some(head) => {
                BUILDING_PACKAGES.with(|held| {
                    held.borrow_mut()
                        .push((prefix.to_string(), head.to_string()))
                });
                BuildingPackage(true)
            }
            None => BuildingPackage(false),
        }
    }
}

impl Drop for BuildingPackage {
    fn drop(&mut self) {
        if self.0 {
            BUILDING_PACKAGES.with(|held| {
                held.borrow_mut().pop();
            });
        }
    }
}

fn type_bounds_open() -> bool {
    std::env::var("OXIDELICA_NO_TYPE_BOUND_MOD").as_deref() != Ok("1")
}

/// Whether a type's start is read where its package gives it.
fn type_starts_open() -> bool {
    std::env::var("OXIDELICA_NO_TYPE_START_MOD").as_deref() != Ok("1")
}

/// The start a type declared in a package is given, read in that
/// package: `extends PartialTwoPhaseMedium(SpecificEnthalpy(start =
/// h_default), h_default = 420e3)` is how every medium says where its
/// enthalpy starts, and the type's own `start = h_default` names a
/// constant of whichever package the type was reached through.
///
/// Neither was read. The modifier on the extends clause was dropped,
/// and the variable fell to the nominal of the interface's type - `1e6`
/// for an enthalpy whose medium says `4.2e5`, a silent default. The
/// type's own start was carried out with its names relative, and then
/// refused as `unknown variable h_default` or, prefixed with an
/// instance path, named something nobody declared.
///
/// Taken only when it settles to a number in the package. A start that
/// is still an expression there - a choice between reference
/// enthalpies, a call - is left to the reading that stood before,
/// rather than carried out with names that mean something only in the
/// package that wrote them.
fn start_given_to_type(
    registry: &HashMap<&str, &ClassDef>,
    written: &str,
    scope: &str,
    imports: &[(String, String)],
    attributes: &[(String, Expr)],
) -> Option<Expr> {
    // The cheap answers first, since this is asked of every variable
    // declared with a type alias. A type that writes a number for its
    // own start keeps it, and the package's word is never taken over
    // it, so there is nothing to look for.
    let own = attributes.iter().find(|(name, _)| name == "start");
    if matches!(own, Some((_, Expr::Number(_)))) {
        return None;
    }
    let (head, tail) = written.rsplit_once('.')?;
    // The same type is declared with from the same scope thousands of
    // times over one model, and the answer depends on nothing else
    // while the registry stands: the type as written, where it was
    // written with the imports in view there, and the type's own
    // start, which those decide.
    let standing = lookup::REGISTRY_STANDS.with(|stands| stands.get());
    let world = super::enclosing_models::world(registry, &[scope]);
    let key = (
        written.to_string(),
        scope.to_string() + &world,
        imports.to_vec(),
    );
    if standing {
        if let Some(known) = PACKAGE_STARTS.with(|held| held.borrow().get(&key).cloned()) {
            return known;
        }
    }
    let answer = package_start(registry, head, tail, scope, imports, own, "start");
    if standing {
        PACKAGE_STARTS.with(|held| held.borrow_mut().insert(key, answer.clone()));
    }
    answer
}

/// The search behind [`start_given_to_type`], once its cheap answers
/// have said nothing.
fn package_start(
    registry: &HashMap<&str, &ClassDef>,
    head: &str,
    tail: &str,
    scope: &str,
    imports: &[(String, String)],
    own: Option<&(String, Expr)>,
    attribute: &str,
) -> Option<Expr> {
    let wanted = format!("{tail}.{attribute}");
    // And where no extends clause in the whole library says a word
    // about this type's start, and the type said nothing either, the
    // walk through the bases would only come back empty.
    if own.is_none() && !some_extends_says(registry, &wanted) {
        return None;
    }
    let package = lookup(registry, head, scope, imports)?;
    // The nearest extends clause that says it, breadth first, so that a
    // medium's own word outranks what its bases say.
    let mut queue: std::collections::VecDeque<(&ClassDef, usize)> =
        std::collections::VecDeque::from([(package, 0)]);
    let mut found = None;
    while let Some((at, depth)) = queue.pop_front() {
        if depth > MAX_DEPTH {
            break;
        }
        if let Some((_, value)) = at
            .extends
            .iter()
            .flat_map(|extend| extend.modifiers.iter())
            .find(|(name, _)| *name == wanted)
        {
            found = Some(value.clone());
            break;
        }
        for extend in &at.extends {
            if let Some(base) = lookup(registry, &extend.base, &at.name, &at.imports) {
                queue.push_back((base, depth + 1));
            }
        }
    }
    let value = match found {
        Some(value) => value,
        None => own?.1.clone(),
    };
    match substitute_class_constants(&value, registry, &package.name, &package.imports, &[]) {
        settled @ Expr::Number(_) => Some(settled),
        _ => None,
    }
}

thread_local! {
    /// The packages of the classes being instantiated, outermost first.
    static BUILDING_PACKAGES: std::cell::RefCell<Vec<(String, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Every `Type.start` some extends clause of the registry writes,
    /// gathered once while the registry stands.
    pub(super) static STARTS_WRITTEN: std::cell::RefCell<Option<HashSet<String>>> =
        const { std::cell::RefCell::new(None) };
    /// What [`start_given_to_type`] answered, by the type as written
    /// the scope it was written in and the imports in view there, while
    /// the registry stands.
    #[expect(clippy::type_complexity)]
    pub(super) static PACKAGE_STARTS: std::cell::RefCell<
        HashMap<(String, String, Vec<(String, String)>), Option<Expr>>,
    > =
        std::cell::RefCell::new(HashMap::new());
}

/// Whether any extends clause of the registry modifies `wanted`, which
/// is a `Type.start`. Gathered once per standing registry: the set is
/// bounded by what the library writes, and a registry that does not
/// stand is asked afresh.
fn some_extends_says(registry: &HashMap<&str, &ClassDef>, wanted: &str) -> bool {
    let gather = || -> HashSet<String> {
        registry
            .values()
            .flat_map(|class| class.extends.iter())
            .flat_map(|extend| extend.modifiers.iter())
            .filter(|(name, _)| {
                [".start", ".min", ".max"]
                    .iter()
                    .any(|attribute| name.ends_with(attribute))
            })
            .map(|(name, _)| name.clone())
            .collect()
    };
    if !lookup::REGISTRY_STANDS.with(|stands| stands.get()) {
        return gather().contains(wanted);
    }
    STARTS_WRITTEN.with(|held| {
        held.borrow_mut()
            .get_or_insert_with(gather)
            .contains(wanted)
    })
}

/// Whether a class is a handle to something outside Modelica: itself
/// `ExternalObject`, or built on one.
pub(super) fn descends_from_external_object(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
) -> bool {
    if class.name == "ExternalObject" {
        return true;
    }
    if depth > MAX_DEPTH {
        return false;
    }
    class.extends.iter().any(|extend| {
        lookup(registry, &extend.base, &class.name, &class.imports)
            .is_some_and(|base| descends_from_external_object(registry, base, depth + 1))
    })
}

/// Whether a base of this class declares `component` in the very same
/// words the class writes itself.
///
/// The quasi-static magnetic library writes `SI.AngularVelocity omega =
/// der(port_p.reference.gamma)` in `TwoPortElementary` and writes the
/// same line again in `EddyCurrent`, which extends it. Two declarations
/// of one name are one element, and the language says so: an element
/// handed down more than once is included once. Kept whole - the same
/// type, the same variability, the same binding - because a class that
/// changes any of those is saying something, and what it says is not
/// for this rule to swallow. Taken apart, the model has two equations
/// for one derivative and cannot be run at all.
///
/// A binding is not what makes the repetition: `TwoPinElementary`
/// declares a bare `SI.AngularVelocity omega` and states it in an
/// equation, and `TwoPin`, which extends it, declares the identical
/// bare `omega` again. Asking for a binding to be present let that
/// shape through, and the flat model then carried two unknowns called
/// `omega` with one equation between them - every quasi-static
/// component of the electrical library one unknown over. What the rule
/// asks instead is that the two declarations agree in every respect
/// that can be compared, the attributes a modifier may carry among
/// them: a class that changes a `start`, a `min` or a unit is saying
/// something, and only a word-for-word repetition says nothing.
pub(super) fn a_base_says_the_same(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    component: &Component,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return false;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        }
        .filter(|found| found.name != class.name);
        let Some(base) = base else {
            continue;
        };
        let twin = base.components.iter().any(|held| {
            held.name == component.name
                && held.type_name == component.type_name
                && held.variability == component.variability
                && held.causality == component.causality
                && held.dimensions == component.dimensions
                && held.binding == component.binding
                && held.modifiers == component.modifiers
                && held.start == component.start
                && held.fixed == component.fixed
                && held.min == component.min
                && held.max == component.max
                && held.unit == component.unit
                && held.condition == component.condition
                && held.flow == component.flow
                && held.stream == component.stream
                && held.scope == component.scope
                && !held.replaceable
                && !component.redeclaration
        });
        if twin || a_base_says_the_same(registry, base, component, depth + 1) {
            return true;
        }
    }
    false
}

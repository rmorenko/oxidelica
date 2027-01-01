//! What a class may hold, and who may reach into it.
//!
//! The rules of the language's class restrictions, none of which
//! changes the flat model by so much as an equation - which is exactly
//! why they are worth checking. A model that breaks one is written on
//! something the library never promised, and it will break again the
//! next time the library moves.
//!
//! What `protected` keeps back is visible inside its own class and
//! inside the classes extending it, and nowhere else. A class holding
//! a component may write its public members - `r.R`, `pin.v` - and may
//! not write the ones the component's class kept back, whether by
//! naming one or by modifying it from the declaration; and a class
//! kept back the same way may not be named from outside the class
//! holding it. A member that is not found where it is looked for is
//! left alone: it may be inherited from somewhere this does not reach.
//!
//! A `block` is a model whose connectors all have a direction, so that
//! what goes in and what comes out is decided by the declaration
//! rather than by what it is connected to, and which settles the
//! outputs it declares rather than leaving them to the model around
//! it.

use super::*;

/// Refuse any reach into what a component's class keeps to itself.
///
/// The check is of one class against the components it declares, so it
/// is made once per class rather than once per instance.
pub(super) fn nothing_reaches_inside<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    // What each component in view is of, the inherited ones included:
    // a class reaches into what it holds however the holding came
    // about. Types with no members to keep back are left out.
    let mut own: HashMap<String, String> = HashMap::new();
    with_bases(registry, class, 0, &mut |of| {
        for component in &of.components {
            if !is_primitive(&component.type_name) {
                own.entry(component.name.clone())
                    .or_insert_with(|| component.type_name.clone());
            }
        }
    });
    if own.is_empty() {
        return Ok(());
    }
    // The class a component is of, looked up once however many times
    // it is reached into.
    let mut of: HashMap<String, Option<&'a ClassDef>> = HashMap::new();
    let mut kept_back = |component: &str, member: &str| -> bool {
        let Some(type_name) = own.get(component) else {
            return false;
        };
        let found = of
            .entry(component.to_string())
            .or_insert_with(|| lookup(registry, type_name, &class.name, imports));
        let Some(found) = *found else { return false };
        // What the component's class keeps back, and what the classes
        // it extends keep back: inheriting a declaration does not
        // publish it.
        let mut kept = false;
        with_bases(registry, found, 0, &mut |step| {
            kept = kept
                || step
                    .components
                    .iter()
                    .any(|one| one.name == member && one.protected);
        });
        kept || brought_behind(registry, found, member, 0)
    };

    // Naming the member: `m.inertia` anywhere a value is written.
    let mut reached = None;
    every_value(class, &mut |expr| {
        if reached.is_none() {
            reached = reaching(expr, &mut kept_back);
        }
    });

    // Modifying it from the declaration: `Motor m(inertia = 2)`.
    for component in &class.components {
        for (name, _) in &component.modifiers {
            // A modifier path reaches the component's own member
            // first; what is written under that member is the member's
            // business.
            if reached.is_none() && kept_back(&component.name, head(name)) {
                reached = Some((component.name.clone(), head(name).to_string()));
            }
        }
    }

    match reached {
        None => Ok(()),
        Some((component, member)) => Err(format!(
            "`{component}.{member}` reaches a `protected` declaration of `{}`, which \
             is visible only inside that class and the classes extending it",
            own[&component]
        )),
    }
}

/// Whether a restriction on `extends` is left unasked, as it was:
/// `OXIDELICA_EXTENDS_UNHELD=1`.
fn extends_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_EXTENDS_UNHELD").is_some())
}

/// The class an `extends` names, itself where it names itself.
fn base_of<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    class: &ClassDef,
    extend: &Extend,
) -> Option<&'c ClassDef> {
    match extend.from_base {
        true => super::inheritance::inherited_class(registry, class, &extend.base, 0),
        false => lookup(registry, &extend.base, &class.name, &class.imports),
    }
}

/// Whether a class has a member only by an `extends` it wrote under
/// `protected`.
fn brought_behind(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    member: &str,
    depth: usize,
) -> bool {
    if extends_unheld() || depth > MAX_DEPTH {
        return false;
    }
    class.extends.iter().any(|extend| {
        base_of(registry, class, extend)
            .filter(|base| base.name != class.name)
            .is_some_and(|base| match extend.protected {
                true => !matches!(
                    element(registry, base, member),
                    Element::Missing | Element::Unknown
                ),
                false => brought_behind(registry, base, member, depth + 1),
            })
    })
}

/// Whether a name is one of the types the language brings itself.
fn is_predefined(name: &str) -> bool {
    matches!(name, "Real" | "Integer" | "Boolean" | "String" | "Clock")
}

/// Whether a base is taken whatever its name goes through, and `each`
/// wherever it is written: `OXIDELICA_BASES_UNHELD=1`, the old reading.
fn bases_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_BASES_UNHELD").is_some())
}

/// The part of a base's name that is `replaceable` where it is declared
/// (7.1.4). `extends P.T` of a replaceable `T` is a class whose own
/// elements change with a redeclaration made somewhere else.
///
/// The first name is looked for in the classes around, and only as they
/// themselves declare it: one they inherit may have been closed on the
/// way, and nothing is said of it.
fn replaceable_on_the_way(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    base: &str,
) -> Option<String> {
    let declared = |holder: &str, name: &str| {
        let alias = registry
            .get(holder)
            .and_then(|holder| holder.class_aliases.iter().find(|a| a.name == name));
        match alias {
            Some(alias) => Some(alias.replaceable),
            None => registry
                .get(format!("{holder}.{name}").as_str())
                .map(|found| found.replaceable),
        }
    };
    let mut around = class.name.as_str();
    let first = head(base);
    loop {
        match declared(around, first) {
            Some(true) => return Some(first.to_string()),
            Some(false) => break,
            None => {}
        }
        match around.rsplit_once('.') {
            Some((further, _)) => around = further,
            None => break,
        }
    }
    base.match_indices('.').find_map(|(at, _)| {
        let holder = lookup(registry, &base[..at], &class.name, &class.imports)?;
        let name = head(&base[at + 1..]);
        (declared(&holder.name, name) == Some(true))
            .then(|| base[..at + 1 + name.len()].to_string())
    })
}

/// Whether a base is found only by what another `extends` of the same
/// class brings (7.1): the clauses are read together, so none of them
/// may lean on what one of the others inherits.
fn found_in_a_base(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    extend: &Extend,
    found: &ClassDef,
) -> bool {
    let first = head(&extend.base);
    let mut brought = false;
    for other in class.extends.iter().filter(|e| e.base != extend.base) {
        let Some(base) = base_of(registry, class, other) else {
            continue;
        };
        with_bases(registry, base, 0, &mut |step| {
            let inside = format!("{}.{first}", step.name);
            brought |= found.name == inside || found.name.starts_with(&format!("{inside}."));
        });
    }
    // One that stands around the class as well is found without them.
    let holder = found.name.rsplit_once('.').map_or("", |(holder, _)| holder);
    brought && class.name != holder && !class.name.starts_with(&format!("{holder}."))
}

/// Refuse `each` where nothing on the way is an array (7.2.5): there is
/// no element for it to reach each of. A name on the way whose class
/// cannot be told says nothing.
pub(super) fn every_each_has_an_array(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if bases_unheld() {
        return Ok(());
    }
    for component in &class.components {
        if !component.dimensions.is_empty() {
            continue;
        }
        for path in &component.each_modifiers {
            let target = settled(registry, class, class, &component.type_name, imports);
            if target.is_some_and(|on| no_array_on_the_way(registry, on, path)) {
                return Err(format!(
                    "`{}` writes `each {path}` on `{}`, and nothing there is an array",
                    class.name, component.name
                ));
            }
        }
    }
    Ok(())
}

/// Whether a path from a class is known to go through no array.
fn no_array_on_the_way<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    class: &'c ClassDef,
    path: &str,
) -> bool {
    let mut at = class;
    let mut rest = Some(path);
    while let Some(asked) = rest {
        // A type is a value, and what is left of the path an attribute.
        let mut depth = 0;
        while let Some((target, _)) = &at.alias_of {
            if !at.alias_dimensions.is_empty() || depth > MAX_DEPTH {
                return false;
            }
            if is_predefined(target) {
                return true;
            }
            let Some(next) = lookup(registry, target, &at.name, &at.imports) else {
                return false;
            };
            at = next;
            depth += 1;
        }
        let name = head(asked);
        let mut next = None;
        let mut whole = false;
        with_bases(registry, at, 0, &mut |step| {
            if let Some(held) = step.components.iter().find(|c| c.name == name) {
                whole = held.dimensions.is_empty() && !held.replaceable && !held.redeclaration;
                next = match is_predefined(&held.type_name) {
                    true => None,
                    false => {
                        let of = settled(registry, at, step, &held.type_name, &step.imports);
                        whole &= of.is_some();
                        of
                    }
                };
            }
        });
        if !whole {
            return false;
        }
        rest = asked.split_once('.').map(|(_, below)| below);
        let Some(of) = next else {
            return true;
        };
        // The last name may itself be of a type that is an array.
        if rest.is_none() {
            let mut last = of;
            for _ in 0..MAX_DEPTH {
                if !last.alias_dimensions.is_empty() {
                    return false;
                }
                let Some((target, _)) = &last.alias_of else {
                    return true;
                };
                if is_predefined(target) {
                    return true;
                }
                let Some(next) = lookup(registry, target, &last.name, &last.imports) else {
                    return false;
                };
                last = next;
            }
            return false;
        }
        at = of;
    }
    false
}

/// Refuse a class that comes to extend itself (7.1), and one that
/// extends a package without being one (7.1.3).
///
/// `model A extends A;` ran as though the clause were not there.
pub(super) fn every_base_may_be_one(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    if extends_unheld() {
        return Ok(());
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut ahead = vec![class];
    while let Some(step) = ahead.pop() {
        // A predefined type is a base for a type and a connector.
        if let Some((target, _)) = step.alias_of.as_ref().filter(|(target, _)| {
            !bases_unheld()
                && is_predefined(target)
                && !matches!(step.kind, ClassKind::Type | ClassKind::Connector)
        }) {
            return Err(format!(
                "`{}` is a {} and extends the predefined type `{target}`",
                step.name,
                super::stands_in::kind_word(step.kind),
            ));
        }
        for extend in &step.extends {
            if !extend.from_base && !bases_unheld() {
                if let Some(open) = replaceable_on_the_way(registry, step, &extend.base) {
                    return Err(format!(
                        "`{}` extends `{}`, and `{open}` is replaceable",
                        step.name, extend.base
                    ));
                }
            }
            let Some(base) = base_of(registry, step, extend) else {
                continue;
            };
            if !extend.from_base && !bases_unheld() && found_in_a_base(registry, step, extend, base)
            {
                return Err(format!(
                    "`{}` extends `{}`, which it has only by another class it extends",
                    step.name, extend.base
                ));
            }
            // One that redeclares what it inherited goes by its name.
            if base.name == class.name && !extend.from_base {
                return Err(format!("`{}` extends itself", class.name));
            }
            if base.kind == ClassKind::Package && step.kind != ClassKind::Package {
                return Err(format!(
                    "`{}` is a {} and extends the package `{}`",
                    step.name,
                    super::stands_in::kind_word(step.kind),
                    base.name
                ));
            }
            if !seen.contains(&base.name.as_str()) {
                seen.push(&base.name);
                ahead.push(base);
            }
        }
    }
    Ok(())
}

/// Refuse a package or a function that extends what may be redeclared
/// (7.1.4). [`every_base_may_be_one`] asks this of a class as it is built,
/// and these two are never built: `package Z extends S` beside a
/// `replaceable package S` was the default of `S` for good. A class written
/// short extends nothing, `package X = S`, and may be what `S` becomes.
/// `OXIDELICA_PACKAGE_BASES_UNHELD=1` lets them by.
pub(super) fn no_package_extends_a_replaceable(
    classes: &[ClassDef],
    registry: &HashMap<&str, &ClassDef>,
) -> Result<(), String> {
    if bases_unheld() || std::env::var_os("OXIDELICA_PACKAGE_BASES_UNHELD").is_some() {
        return Ok(());
    }
    // Most names are nowhere replaceable, and are not looked for.
    let open: std::collections::HashSet<&str> = classes
        .iter()
        .filter(|class| class.replaceable)
        .filter_map(|class| class.name.rsplit('.').next())
        .chain(classes.iter().flat_map(|class| {
            let aliases = class.class_aliases.iter();
            aliases.filter(|a| a.replaceable).map(|a| a.name.as_str())
        }))
        .collect();
    let written = classes
        .iter()
        .filter(|class| matches!(class.kind, ClassKind::Package | ClassKind::Function))
        .filter(|class| !class.written_short);
    for class in written {
        for extend in class.extends.iter().filter(|extend| !extend.from_base) {
            let first = head(&extend.base);
            if open.contains(first) && nearest_is_replaceable(registry, &class.name, first) {
                return Err(format!(
                    "`{}` extends `{}`, and `{first}` is replaceable",
                    class.name, extend.base
                ));
            }
        }
    }
    Ok(())
}

/// Whether the nearest class of this name around a class is `replaceable`.
fn nearest_is_replaceable(registry: &HashMap<&str, &ClassDef>, class: &str, name: &str) -> bool {
    let mut around = class;
    while let Some((holder, _)) = around.rsplit_once('.') {
        let alias = registry
            .get(holder)
            .and_then(|holder| holder.class_aliases.iter().find(|a| a.name == name));
        if let Some(alias) = alias {
            return alias.replaceable;
        }
        if let Some(found) = registry.get(format!("{holder}.{name}").as_str()) {
            return found.replaceable;
        }
        around = holder;
    }
    false
}

/// Refuse naming a class that the class holding it keeps back.
///
/// A class declared under `protected` is one its holder wrote for
/// itself: a helper function, a working record. It may be named inside
/// that holder and inside what the holder holds, and not from outside
/// - which is what a qualified name reaching in would be.
///
/// The two ways a class is named are looked at: what a component is
/// declared to be, and what a call names. A constant read out of a
/// package is not one of these and is left alone.
pub(super) fn no_class_kept_back_is_named_from_outside(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    // Every qualified name this class writes where a class is meant.
    let mut named: Vec<String> = class
        .components
        .iter()
        .map(|component| component.type_name.clone())
        .chain(class.extends.iter().map(|extend| extend.base.clone()))
        .collect();
    every_value(class, &mut |expr| {
        expr.for_each(&mut |inside| {
            if let Expr::Call(name, _) = inside {
                named.push(name.clone());
            }
        });
    });

    for name in named {
        if !name.contains('.') {
            continue;
        }
        let Some(found) = lookup(registry, &name, &class.name, imports) else {
            continue;
        };
        let Some((holder, _)) = found.name.rsplit_once('.') else {
            continue;
        };
        // Inside the holder, or inside something the holder holds, the
        // name is the class's own to write.
        if !found.protected || class.name == holder || class.name.starts_with(&format!("{holder}."))
        {
            continue;
        }
        return Err(format!(
            "`{name}` names a class `{holder}` keeps to itself; a `protected` class is \
             named inside the class holding it and inside the classes extending it, \
             and nowhere else"
        ));
    }
    Ok(())
}

/// Refuse a `block` that holds a connector nothing gave a direction.
///
/// A `block` is a model whose every connector is causal: what goes in
/// and what comes out is decided by the declaration rather than by
/// what it is connected to. The direction may be written on the
/// component, on the short definition its connector came from - the
/// standard library's `connector RealInput = input Real` - or on
/// every variable the connector declares.
pub(super) fn every_connector_of_a_block_is_causal(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    for component in &class.components {
        if component.causality != Causality::None {
            continue;
        }
        let Some(of) = lookup(registry, &component.type_name, &class.name, &class.imports) else {
            continue;
        };
        // An `expandable connector` is a bus: what it carries is put
        // there by the connections that name it, and the direction
        // comes with it. There is nothing here to read a direction off.
        if of.kind != ClassKind::Connector || of.alias_causality != Causality::None || of.expandable
        {
            continue;
        }
        // A connector built of variables of its own is causal where
        // every one of them says which way it goes. A parameter is not
        // a signal and says nothing either way, and neither does an
        // empty connector.
        let signals: Vec<&Component> = of
            .components
            .iter()
            .filter(|inside| {
                matches!(
                    inside.variability,
                    Variability::Continuous | Variability::Discrete
                )
            })
            .collect();
        if !signals.is_empty()
            && signals
                .iter()
                .all(|inside| inside.causality != Causality::None)
        {
            continue;
        }
        return Err(format!(
            "`{}.{}` is a connector of a `block` and nothing says which way it goes; \
             a block's connectors are `input` or `output`, written on the declaration, \
             on the connector or on every variable it holds",
            class.name, component.name
        ));
    }
    Ok(())
}

/// Refuse a `block` that leaves one of its own outputs to somebody
/// else to work out.
///
/// A block is locally balanced: an input comes from outside and an
/// output is settled inside, so a block declaring an output that
/// nothing in it ever mentions is an interface being used as though it
/// were finished. Whether the model around it happens to balance out
/// is beside the point - the block is what does not.
///
/// A `partial` block is exactly the case where the outputs are left
/// for whoever extends it, and is not asked.
///
/// What counts as mentioning is wide on purpose: a name written
/// anywhere in an equation, a connection, an algorithm or a
/// declaration value of the block or of anything it extends. Nothing
/// here works out which side of an equation settles what, so the only
/// thing refused is an output nobody speaks of at all.
pub(super) fn every_output_of_a_block_is_settled_inside(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    if class.partial {
        return Ok(());
    }
    let mut outputs: Vec<(String, String)> = Vec::new();
    let mut spoken = HashSet::new();
    let mut ask = |of: &ClassDef| {
        for component in &of.components {
            let causal = component.causality == Causality::Output
                || lookup(registry, &component.type_name, &of.name, &of.imports)
                    .is_some_and(|found| found.alias_causality == Causality::Output);
            if causal && component.condition.is_none() {
                outputs.push((component.name.clone(), of.name.clone()));
            }
            if component.binding.is_some() {
                spoken.insert(component.name.clone());
            }
        }
        // `extends Base(y = 2 * u)` settles an inherited output from
        // the declaration that inherits it.
        for extend in &of.extends {
            for (name, _) in &extend.modifiers {
                spoken.insert(head(name).to_string());
            }
        }
        every_value(of, &mut |expr| {
            let mut names = Vec::new();
            expr.collect_refs(&mut names);
            spoken.extend(names.into_iter().map(|name| head(name).to_string()));
        });
    };
    with_bases(registry, class, 0, &mut ask);

    match outputs.iter().find(|(name, _)| !spoken.contains(name)) {
        None => Ok(()),
        Some((name, of)) => Err(format!(
            "`{of}.{name}` is an output of a `block` and nothing in the block settles it; \
             a block's outputs are worked out inside it and its inputs come from outside, \
             which is what makes it a block rather than a model"
        )),
    }
}

/// Whether a redeclaration is taken as it comes, aimed at something or
/// not: `OXIDELICA_REDECLARES_UNHELD=1`, the old reading.
pub(super) fn redeclares_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_REDECLARES_UNHELD").is_some())
}

/// What a class has under a name, for a redeclaration to replace.
enum Element {
    /// Something that may be reached.
    Open,
    /// A component the class keeps to itself.
    KeptBack,
    /// Nothing, and every base was asked.
    Missing,
    /// Nothing was found, and not every base could be.
    Unknown,
    /// Something a class on the way gave a value written `final`.
    Settled,
}

fn element(registry: &HashMap<&str, &ClassDef>, class: &ClassDef, name: &str) -> Element {
    let mut found = None;
    let mut whole = true;
    with_bases(registry, class, 0, &mut |step| {
        if let Some(held) = step
            .components
            .iter()
            .find(|c| c.name == name && !c.redeclaration)
        {
            found = Some(match held.protected {
                true => Element::KeptBack,
                false => Element::Open,
            });
        } else if step.class_aliases.iter().any(|a| a.name == name)
            || registry.contains_key(format!("{}.{name}", step.name).as_str())
        {
            found = found.take().or(Some(Element::Open));
        }
        whole = whole
            && step.alias_of.is_none()
            // The literals are all it declares, and `start` is not one.
            && step.enumeration.is_empty()
            && step.extends.iter().all(|extend| match extend.from_base {
                true => false,
                false => lookup(registry, &extend.base, &step.name, &step.imports)
                    .is_some_and(|base| base.name != step.name),
            });
    });
    match (found, whole) {
        (Some(element), _) => element,
        (None, true) => Element::Missing,
        (None, false) => Element::Unknown,
    }
}

/// Whether a name written `final` is the one a path leads to, or one
/// the path goes through.
fn reached(finals: &[String], path: &str) -> bool {
    finals.iter().any(|name| {
        path.strip_prefix(name.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// What a path of names leads to from a class: `b.a` is the `a` of what
/// the component `b` is of. Followed only where a component says of
/// itself what it is, since a replaceable one may be something else by
/// the time the path is read. The class where the walk ended comes
/// back with the answer, and the name it was asked for.
fn element_at<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    class: &'c ClassDef,
    path: &str,
) -> (Element, String, String) {
    let mut at = class;
    let mut rest = path;
    loop {
        if let Some(found) = attribute_out_of_reach(registry, at, Some(rest)) {
            return found;
        }
        let name = head(rest).to_string();
        let below = rest.split_once('.').map(|(_, below)| below);
        let mut last = false;
        with_bases(registry, at, 0, &mut |step| {
            last |= step
                .extends
                .iter()
                .any(|e| reached(&e.final_modifiers, rest))
                || below.is_some_and(|below| {
                    step.components
                        .iter()
                        .any(|c| c.name == name && reached(&c.final_modifiers, below))
                });
        });
        if last {
            return (Element::Settled, at.name.clone(), rest.to_string());
        }
        let found = element(registry, at, &name);
        let here = (at.name.clone(), name.clone());
        let Some(below) = below else {
            return (found, here.0, here.1);
        };
        // The first name is judged for being kept back, and those
        // under it only for being there at all.
        if !matches!(found, Element::Open) {
            return (found, here.0, here.1);
        }
        let mut next = None;
        let mut builtin = None;
        with_bases(registry, at, 0, &mut |step| {
            if let Some(held) = step.components.iter().find(|c| c.name == name) {
                if !held.redeclaration && !attribute_of(&held.type_name, below) {
                    builtin = Some(held.type_name.clone());
                }
                next = match held.replaceable || held.redeclaration {
                    true => None,
                    false => settled(registry, at, step, &held.type_name, &step.imports),
                };
            }
        });
        if let Some(builtin) = builtin {
            return (Element::Missing, builtin, below.to_string());
        }
        match next {
            Some(class) => at = class,
            None => return (Element::Unknown, here.0, here.1),
        }
        rest = below;
    }
}

/// The class a type name written in `writer` leads to, where nothing
/// from outside can lead it elsewhere. `Medium.State` with a replaceable
/// `Medium` is whatever the medium handed in has under `State`, and the
/// default's fields are no judge of that. The aliases are asked for
/// from `whole`, since a class further out may replace what a base
/// declares.
fn settled<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    whole: &ClassDef,
    writer: &ClassDef,
    type_name: &str,
    imports: &[(String, String)],
) -> Option<&'c ClassDef> {
    let first = head(type_name);
    let mut open = false;
    with_bases(registry, whole, 0, &mut |step| {
        open |= step
            .class_aliases
            .iter()
            .any(|a| a.name == first && (a.replaceable || a.redeclaration));
    });
    match open {
        true => None,
        false => lookup(registry, type_name, &writer.name, imports),
    }
}

/// Refuse a constant that is given the size of a variable or a parameter.
///
/// `size(v, 1)` is a parameter expression where `v` is declared in a class
/// that is no function (3.8.3), and a constant is given none (3.8). By the
/// time the model is flat the size is a number, so it is asked here. The
/// size of a constant is a constant expression (3.8.2) and stays.
/// `OXIDELICA_CONSTANTS_FROM_SIZES=1` lets it by.
pub(super) fn no_constant_is_given_a_size(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if class.kind == ClassKind::Function
        || std::env::var_os("OXIDELICA_CONSTANTS_FROM_SIZES").is_some()
    {
        return Ok(());
    }
    let measured = |value: &Expr| {
        let mut found = None;
        value.for_each(&mut |inner| match inner {
            Expr::Call(called, of) if called == "size" => {
                if let (None, Some(Expr::Ref(name))) = (&found, of.first()) {
                    let varies = declared_as(registry, class, name)
                        .is_some_and(|held| held != Variability::Constant);
                    found = varies.then(|| name.clone());
                }
            }
            _ => {}
        });
        found
    };
    let refuse = |constant: &str, name: String| {
        Err(format!(
            "`{constant}` of `{}` is a constant but is given the size of `{name}`, which is \
             a parameter expression",
            class.name
        ))
    };
    for component in &class.components {
        if component.variability == Variability::Constant {
            if let Some(name) = component.binding.as_ref().and_then(measured) {
                return refuse(&component.name, name);
            }
        }
        for (path, value) in &component.modifiers {
            let Some(name) = measured(value) else {
                continue;
            };
            let of = settled(registry, class, class, &component.type_name, imports);
            if of.and_then(|of| declared_as(registry, of, path)) == Some(Variability::Constant) {
                return refuse(&format!("{}.{path}", component.name), name);
            }
        }
    }
    for extend in &class.extends {
        for (path, value) in &extend.modifiers {
            let Some(name) = measured(value) else {
                continue;
            };
            let of = base_of(registry, class, extend);
            if of.and_then(|of| declared_as(registry, of, path)) == Some(Variability::Constant) {
                return refuse(path, name);
            }
        }
    }
    Ok(())
}

/// The variability a class or a base of it declares a component with, the
/// declaration nearest to the class first. `e.v` is the `v` of what `e` is
/// of, and all of a constant `e` is constant.
fn declared_as(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    path: &str,
) -> Option<Variability> {
    let (name, below) = match path.split_once('.') {
        Some((name, below)) => (name, Some(below)),
        None => (path, None),
    };
    let mut found = None;
    with_bases(registry, class, 0, &mut |step| {
        if let (None, Some(held)) = (&found, step.components.iter().find(|c| c.name == name)) {
            let of = settled(registry, class, step, &held.type_name, &step.imports);
            found = Some((held.variability, of));
        }
    });
    match (found?, below) {
        ((Variability::Constant, _), _) => Some(Variability::Constant),
        ((held, _), None) => Some(held),
        ((_, of), Some(below)) => declared_as(registry, of?, below),
    }
}

/// Refuse a value for one field of a record that has a value whole
/// (7.2.3): `B b(a(x = 4))` over `parameter A a = A(2, 3)`. The field was
/// changed and the rest of the record kept, without a word. An attribute
/// of a field, `a(x(start = 4))`, says nothing of its value and stays.
/// `OXIDELICA_GIVEN_RECORDS_IN_PART=1` is the old reading.
pub(super) fn a_given_record_is_not_given_in_part(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    component: &Component,
    overrides: &[(String, Expr)],
    prefix: &str,
) -> Result<(), String> {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if component.binding.is_none()
        || !overrides
            .iter()
            .any(|(name, _)| head(name) == component.name)
        || overrides.iter().any(|(name, _)| *name == component.name)
        || *OPEN.get_or_init(|| std::env::var_os("OXIDELICA_GIVEN_RECORDS_IN_PART").is_some())
    {
        return Ok(());
    }
    let is_record = |of: &&ClassDef| of.kind == ClassKind::Record;
    let Some(record) =
        lookup(registry, &component.type_name, &class.name, &class.imports).filter(is_record)
    else {
        return Ok(());
    };
    for (path, _) in overrides {
        let Some(field) = path
            .strip_prefix(component.name.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
        else {
            continue;
        };
        let (mut at, mut rest) = (Some(record), Some(field));
        while let (Some(of), Some(path)) = (at, rest) {
            let name = head(path);
            let mut next = None;
            with_bases(registry, of, 0, &mut |step| {
                if let Some(held) = step.components.iter().find(|c| c.name == name) {
                    next = next.or(Some(lookup(
                        registry,
                        &held.type_name,
                        &step.name,
                        &step.imports,
                    )));
                }
            });
            rest = path.split_once('.').map(|(_, below)| below);
            match (next, rest) {
                (Some(_), None) => {
                    return Err(format!(
                        "`{prefix}{}` is given a value whole, and `{prefix}{path_whole}` gives \
                         one to a part of it",
                        component.name,
                        path_whole = format_args!("{}.{field}", component.name),
                    ))
                }
                (Some(below), Some(_)) => at = below.filter(is_record),
                (None, _) => at = None,
            }
        }
    }
    Ok(())
}

/// Whether a modifier of something the class does not have is dropped
/// without a word: `OXIDELICA_MODIFIERS_UNHELD=1`, the old reading.
pub(crate) fn modifiers_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_MODIFIERS_UNHELD").is_some())
}

/// Whether a predefined type has an attribute (4.9). A name that is no
/// predefined type has none of these to be judged by.
pub(crate) fn attribute_of(builtin: &str, attribute: &str) -> bool {
    match builtin {
        "Real" => matches!(
            attribute,
            "quantity"
                | "unit"
                | "displayUnit"
                | "min"
                | "max"
                | "start"
                | "fixed"
                | "nominal"
                | "unbounded"
                | "stateSelect"
        ),
        "Integer" => matches!(attribute, "quantity" | "min" | "max" | "start" | "fixed"),
        "Boolean" | "String" => matches!(attribute, "quantity" | "start" | "fixed"),
        _ => true,
    }
}

/// The attribute a path from a type names and the type does not have,
/// or has given for good. The type is followed through its short
/// definitions down to the predefined one, and what those definitions
/// write is judged too.
fn attribute_out_of_reach<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    class: &'c ClassDef,
    asked: Option<&str>,
) -> Option<(Element, String, String)> {
    let mut at = class;
    let mut names: Vec<&str> = asked.into_iter().collect();
    for _ in 0..MAX_DEPTH {
        let (target, written) = at.alias_of.as_ref()?;
        if let Some(name) = names.iter().find(|name| reached(&at.alias_finals, name)) {
            return Some((Element::Settled, at.name.clone(), name.to_string()));
        }
        names.extend(written.iter().map(|(name, _)| name.as_str()));
        if matches!(target.as_str(), "Real" | "Integer" | "Boolean" | "String") {
            return names
                .into_iter()
                .find(|name| !attribute_of(target, name))
                .map(|name| (Element::Missing, target.clone(), name.to_string()));
        }
        at = lookup(registry, target, &at.name, &at.imports).filter(|on| on.name != at.name)?;
    }
    None
}

/// Refuse a modifier of an element there is not (7.2).
///
/// `Resistor r(r = 100)` for `R = 100` left the resistance at its
/// default and ran. What the class is cannot always be told from here -
/// a base reached through a medium, an alias of a type - and there
/// nothing is said.
pub(super) fn every_modifier_has_its_element(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if modifiers_unheld() {
        return Ok(());
    }
    let why = |found: &Element, of: &str, name: &str| match found {
        Element::Missing => Some(format!("`{of}` declares no `{name}`")),
        Element::Settled => Some(format!("`{of}` gave `{name}` a `final` value")),
        _ => None,
    };
    let judge = |target: Option<&ClassDef>, modifiers: &[(String, Expr)]| {
        let Some(target) = target else {
            return Ok(());
        };
        for (path, _) in modifiers {
            let (found, of, name) = element_at(registry, target, path);
            let Some(why) = why(&found, &of, &name) else {
                continue;
            };
            return Err(format!(
                "`{}` modifies `{path}` of `{}`, and {why}",
                class.name, target.name
            ));
        }
        Ok(())
    };
    for component in &class.components {
        let target = settled(registry, class, class, &component.type_name, imports);
        judge(target, &component.modifiers)?;
        if let Some((found, of, name)) =
            target.and_then(|on| attribute_out_of_reach(registry, on, None))
        {
            return Err(format!(
                "`{}` is of the type `{}`, which modifies `{name}`, and {}",
                component.name,
                component.type_name,
                why(&found, &of, &name).unwrap_or_default()
            ));
        }
    }
    for extend in class.extends.iter().filter(|e| !e.from_base) {
        judge(
            lookup(registry, &extend.base, &class.name, imports),
            &extend.modifiers,
        )?;
    }
    if packages_unheld() {
        return Ok(());
    }
    // And what a short class or a class redeclared writes on its target.
    for alias in class
        .class_aliases
        .iter()
        .filter(|a| !a.modifiers.is_empty())
    {
        judge(
            lookup(registry, &alias.target, &class.name, &class.imports),
            &alias.modifiers,
        )?;
    }
    let redeclares = class.components.iter().flat_map(|c| &c.redeclares);
    let redeclares = redeclares.chain(class.extends.iter().flat_map(|e| &e.redeclares));
    for one in redeclares.filter(|r| r.class_level && !r.modifiers.is_empty()) {
        judge(
            settled(registry, class, class, &one.type_name, imports),
            &one.modifiers,
        )?;
    }
    no_package_is_misbuilt(registry, class, imports)
}

/// Whether a package is let be built with a modifier of what it has not,
/// or over a value it has given for good:
/// `OXIDELICA_PACKAGES_UNHELD=1`, the old reading.
fn packages_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_PACKAGES_UNHELD").is_some())
}

thread_local! {
    /// The packages whose `extends` modifies or redeclares what the base
    /// has not, and why, while the registry stands.
    pub(super) static MISBUILT: std::cell::RefCell<Option<Vec<(String, String)>>> =
        const { std::cell::RefCell::new(None) };
}

/// Refuse a class that names a package built with a modifier of nothing.
///
/// A package is never instantiated, so its own `extends` was judged by
/// nobody: `package P2 = P0(q = 6)` where `P0` has no `q` gave the
/// constants of `P0`. The packages are judged once for all, and the names
/// of a class are followed only where one of them was found wanting.
fn no_package_is_misbuilt(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    let misbuilt = MISBUILT.with(|held| {
        held.borrow_mut()
            .get_or_insert_with(|| misbuilt_packages(registry))
            .clone()
    });
    if misbuilt.is_empty() {
        return Ok(());
    }
    if let Some((_, why)) = misbuilt.iter().find(|(name, _)| *name == class.name) {
        return Err(why.clone());
    }
    let mut named: Vec<String> = Vec::new();
    for component in &class.components {
        named.push(component.type_name.clone());
        named.extend(component.redeclares.iter().map(|r| r.type_name.clone()));
    }
    for extend in &class.extends {
        named.push(extend.base.clone());
        named.extend(extend.redeclares.iter().map(|r| r.type_name.clone()));
    }
    named.extend(imports.iter().map(|(_, target)| target.clone()));
    fn collect(expr: &Expr, named: &mut Vec<String>) {
        if let Expr::Ref(name) | Expr::Call(name, _) = expr {
            named.push(name.clone());
        }
        let _ = expr.map_children(&mut |child| {
            collect(child, named);
            child.clone()
        });
    }
    every_value(class, &mut |expr| collect(expr, &mut named));
    for name in &named {
        let mut path = Some(name.as_str());
        while let Some(at) = path {
            let found = lookup(registry, at, &class.name, imports)
                .filter(|found| found.kind == ClassKind::Package);
            if let Some(found) = found {
                let mut why = None;
                with_bases(registry, found, 0, &mut |step| {
                    let held = misbuilt.iter().find(|(package, _)| *package == step.name);
                    why = why.take().or(held.map(|(_, why)| why.clone()));
                });
                if let Some(why) = why {
                    return Err(why);
                }
            }
            path = at.rsplit_once('.').map(|(up, _)| up);
        }
    }
    Ok(())
}

/// Every package whose `extends` reaches for what its base has not, or
/// has given for good, and every class that holds a class beside the one
/// it inherits by the same name.
fn misbuilt_packages(registry: &HashMap<&str, &ClassDef>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for package in registry.values().filter(|c| c.kind == ClassKind::Package) {
        for extend in package.extends.iter().filter(|e| !e.from_base) {
            if extend.modifiers.is_empty() && extend.redeclares.is_empty() {
                continue;
            }
            let Some(base) = lookup(registry, &extend.base, &package.name, &package.imports) else {
                continue;
            };
            let modified = extend.modifiers.iter().map(|(path, _)| ("modifies", path));
            let replaced = extend.redeclares.iter().map(|r| ("redeclares", &r.name));
            for (does, path) in modified.chain(replaced) {
                let (found, of, name) = element_at(registry, base, path);
                // A declaration that is itself `final` is met where a
                // class is built, which a package never is.
                let mut closed = matches!(found, Element::Settled);
                with_bases(registry, base, 0, &mut |step| {
                    closed |= step
                        .components
                        .iter()
                        .any(|c| c.is_final && c.name == *path);
                });
                let why = match found {
                    Element::Missing => format!("`{of}` declares no `{name}`"),
                    _ if closed && does == "modifies" => {
                        format!("`{of}` gave `{name}` a `final` value")
                    }
                    _ => continue,
                };
                out.push((
                    package.name.clone(),
                    format!(
                        "`{}` {does} `{path}` of `{}`, and {why}",
                        package.name, base.name
                    ),
                ));
            }
        }
    }
    if !package_redeclares_open() {
        for package in registry.values().filter(|c| c.kind == ClassKind::Package) {
            out.extend(
                closed_class_replaced(registry, package).map(|why| (package.name.clone(), why)),
            );
        }
    }
    if !package_repeats_open() || !class_repeats_open() {
        // The classes of every class, told in one pass.
        let mut classes: HashMap<&str, Vec<&str>> = HashMap::new();
        for name in registry.keys() {
            // What the compiler gave an heir is nobody's declaration.
            if super::heirs_packages::written_nowhere(name) {
                continue;
            }
            if let Some((holder, name)) = name.rsplit_once('.') {
                classes.entry(holder).or_default().push(name);
            }
        }
        for own in classes.values_mut() {
            own.sort_unstable();
        }
        for class in registry.values() {
            let package = class.kind == ClassKind::Package;
            let open = match package {
                true => package_repeats_open(),
                false => class_repeats_open(),
            };
            if open {
                continue;
            }
            // The elements of a class that is built are judged there.
            let why = class_said_otherwise(registry, class, &classes).or_else(|| match package {
                true => element_said_otherwise(registry, class),
                false => None,
            });
            out.extend(why.map(|why| (class.name.clone(), why)));
        }
    }
    if std::env::var_os("OXIDELICA_CONSTANTS_REDECLARED").is_none() {
        for package in registry.values().filter(|c| c.kind == ClassKind::Package) {
            out.extend(constant_replaced(registry, package).map(|why| (package.name.clone(), why)));
        }
    }
    // The registry gives them in no order of its own.
    out.sort();
    out
}

/// Whether a package may declare anew, in other words, what it inherits:
/// `OXIDELICA_PACKAGE_REPEATS_OPEN=1`, the old reading.
fn package_repeats_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| std::env::var_os("OXIDELICA_PACKAGE_REPEATS_OPEN").is_some())
}

/// The same of a class that is built: `OXIDELICA_CLASS_REPEATS_OPEN=1`.
/// Apart from the packages, which are judged in another place and at
/// another price.
fn class_repeats_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| std::env::var_os("OXIDELICA_CLASS_REPEATS_OPEN").is_some())
}

/// Refuse a class that declares over again, in other words, what it
/// inherits (7.1).
pub(super) fn every_repeat_is_identical(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    if class_repeats_open() || class.kind == ClassKind::Package {
        return Ok(());
    }
    // As the registry holds it: the class being built may have been given
    // an `inner` nobody wrote, beside the `outer` it inherits.
    let written = registry.get(class.name.as_str()).copied();
    element_said_otherwise(registry, written.unwrap_or(class)).map_or(Ok(()), Err)
}

/// A class that is inherited from, with what the way to it leaves out
/// and what the way writes on it, the nearest first.
struct Ancestor<'c> {
    class: &'c ClassDef,
    left_out: Vec<String>,
    given: Vec<(String, Expr)>,
}

/// Everything a class inherits from, the nearest first on every way.
fn ancestors<'c>(
    registry: &HashMap<&'c str, &'c ClassDef>,
    class: &ClassDef,
    on_the_way: (&[String], &[(String, Expr)]),
    depth: usize,
    out: &mut Vec<Ancestor<'c>>,
) {
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        let Some(base) = base_of(registry, class, extend).filter(|b| b.name != class.name) else {
            continue;
        };
        let mut left_out = on_the_way.0.to_vec();
        left_out.extend(extend.broken.iter().filter_map(|broken| match broken {
            Deselect::Component(name) => Some(name.clone()),
            Deselect::Connection(..) => None,
        }));
        let mut given = on_the_way.1.to_vec();
        given.extend(extend.modifiers.iter().cloned());
        out.push(Ancestor {
            class: base,
            left_out: left_out.clone(),
            given: given.clone(),
        });
        ancestors(registry, base, (&left_out, &given), depth + 1, out);
    }
}

/// A component or a short class that a class declares beside one it
/// inherits by the same name, and not in the same words (7.1). One that
/// says `redeclare` is another matter. An attribute the way to the
/// inherited one modifies is not followed, and there nothing is said.
fn element_said_otherwise(registry: &HashMap<&str, &ClassDef>, class: &ClassDef) -> Option<String> {
    if class.extends.is_empty() || (class.components.is_empty() && class.class_aliases.is_empty()) {
        return None;
    }
    let mut above = Vec::new();
    ancestors(registry, class, (&[], &[]), 0, &mut above);
    let named = |holder: &ClassDef, name: &str| {
        lookup(registry, name, &holder.name, &holder.imports).map(|found| found.name.as_str())
    };
    let one_class = |mine: &str, of: &ClassDef, theirs: &str| {
        mine == theirs || {
            let found = named(class, mine);
            found.is_some() && found == named(of, theirs)
        }
    };
    for own in class.components.iter().filter(|c| !c.redeclaration) {
        let twin = above
            .iter()
            .filter(|held| !held.left_out.contains(&own.name))
            .find_map(|held| {
                let mut theirs = held.class.components.iter();
                Some((held, theirs.find(|c| c.name == own.name)?))
            });
        let Some((held, twin)) = twin else { continue };
        let mut twin = twin.clone();
        let mut given = held.given.iter().filter(|(path, _)| head(path) == own.name);
        if let Some((path, value)) = given.next() {
            if *path != own.name {
                continue;
            }
            twin.binding = Some(value.clone());
        }
        if !one_class(&own.type_name, held.class, &twin.type_name)
            || words_of(own) != words_of(&twin)
        {
            return Some(format!(
                "`{}` declares `{}`, which it inherits from `{}` in other words",
                class.name, own.name, held.class.name
            ));
        }
    }
    for own in class.class_aliases.iter().filter(|a| !a.redeclaration) {
        let twin = above.iter().find_map(|held| {
            let mut aliases = held.class.class_aliases.iter();
            Some((held, aliases.find(|a| a.name == own.name)?))
        });
        let Some((held, twin)) = twin else { continue };
        let words = |alias: &ClassAlias| {
            let mut bare = alias.clone();
            bare.target.clear();
            format!("{bare:?}")
        };
        if !one_class(&own.target, held.class, &twin.target) || words(own) != words(twin) {
            return Some(format!(
                "`{}` declares a class `{}` beside the one it inherits from `{}`, \
                 and does not say `redeclare`",
                class.name, own.name, held.class.name
            ));
        }
    }
    None
}

/// What a declaration says, its type aside: a description and an
/// annotation are no part of it.
fn words_of(component: &Component) -> String {
    let mut bare = component.clone();
    bare.type_name.clear();
    bare.description = None;
    bare.annotations.clear();
    format!("{bare:?}")
}

/// A class that one declares beside one it inherits by the same name,
/// neither the same nor said to `redeclare` it (7.1). A package's own was
/// taken without a word, and a model's own was passed over as quietly.
fn class_said_otherwise(
    registry: &HashMap<&str, &ClassDef>,
    package: &ClassDef,
    classes: &HashMap<&str, Vec<&str>>,
) -> Option<String> {
    let own = classes.get(package.name.as_str())?;
    if package.extends.is_empty() {
        return None;
    }
    let mut above = Vec::new();
    ancestors(registry, package, (&[], &[]), 0, &mut above);
    for name in own {
        if package.class_extensions.iter().any(|said| said == name) {
            continue;
        }
        let mine = format!("{}.{name}", package.name);
        let twin = above.iter().find_map(|held| {
            let theirs = format!("{}.{name}", held.class.name);
            registry
                .contains_key(theirs.as_str())
                .then_some((held, theirs))
        });
        let Some((held, theirs)) = twin else { continue };
        if !one_text(registry, classes, (&mine, &mine), (&theirs, &theirs), 0) {
            return Some(format!(
                "`{}` declares a class `{name}` beside the one it inherits from `{}`, \
                 and does not say `redeclare`",
                package.name, held.class.name
            ));
        }
    }
    None
}

/// Whether two classes are written word for word the same, with every
/// class they hold. Each is told with the class the comparison began at,
/// whose name is no part of what is written.
fn one_text(
    registry: &HashMap<&str, &ClassDef>,
    classes: &HashMap<&str, Vec<&str>>,
    (one, one_top): (&str, &str),
    (other, other_top): (&str, &str),
    depth: usize,
) -> bool {
    let text = |name: &str, top: &str| {
        let mut bare = (*registry.get(name)?).clone();
        bare.description = None;
        bare.annotations.clear();
        bare.experiment = Default::default();
        for component in &mut bare.components {
            component.description = None;
            component.annotations.clear();
        }
        Some(format!("{bare:?}").replace(top, "$"))
    };
    let inside = |name: &str| classes.get(name).map_or(&[][..], Vec::as_slice);
    text(one, one_top) == text(other, other_top)
        && inside(one) == inside(other)
        && depth <= MAX_DEPTH
        && inside(one).iter().all(|name| {
            one_text(
                registry,
                classes,
                (&format!("{one}.{name}"), one_top),
                (&format!("{other}.{name}"), other_top),
                depth + 1,
            )
        })
}

/// A constant of its base that a package redeclares, in its `extends` or
/// in its body (7.3.3: an element declared as constant cannot be
/// redeclared, `replaceable` or not). It is given its value by a
/// modifier. `OXIDELICA_CONSTANTS_REDECLARED=1` lets it by.
fn constant_replaced(registry: &HashMap<&str, &ClassDef>, package: &ClassDef) -> Option<String> {
    let in_the_body = package.components.iter().filter(|c| c.redeclaration);
    let in_the_body: Vec<&str> = in_the_body.map(|c| c.name.as_str()).collect();
    package.extends.iter().find_map(|extend| {
        let clause = extend.redeclares.iter().filter(|r| !r.class_level);
        let mut names = in_the_body
            .iter()
            .copied()
            .chain(clause.map(|r| r.name.as_str()))
            .peekable();
        names.peek()?;
        let base = base_of(registry, package, extend)?;
        names.find_map(|name| {
            let mut constant = None;
            with_bases(registry, base, 0, &mut |step| {
                let held = step.components.iter().find(|c| c.name == name);
                if held.is_some_and(|c| c.variability == Variability::Constant) {
                    constant = Some(step.name.clone());
                }
            });
            constant.map(|of| {
                format!(
                    "`{}` redeclares `{name}` of `{of}`, which is a constant, and a constant \
                     is not redeclared",
                    package.name
                )
            })
        })
    })
}

/// Whether a package may redeclare what its base did not declare
/// `replaceable`: `OXIDELICA_PACKAGE_REDECLARES_OPEN=1`, the old reading.
fn package_redeclares_open() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OPEN.get_or_init(|| std::env::var_os("OXIDELICA_PACKAGE_REDECLARES_OPEN").is_some())
}

/// A class of its base that a package redeclares, in its `extends` or in
/// its body, and that the base did not declare `replaceable` (7.3). A
/// model is asked this where it is built, and a package never is.
fn closed_class_replaced(
    registry: &HashMap<&str, &ClassDef>,
    package: &ClassDef,
) -> Option<String> {
    let in_the_body: Vec<&str> = package
        .class_extensions
        .iter()
        .map(String::as_str)
        .chain(
            package
                .class_aliases
                .iter()
                .filter(|a| a.redeclaration)
                .map(|a| a.name.as_str()),
        )
        .collect();
    package
        .extends
        .iter()
        .filter(|e| !e.from_base)
        .find_map(|extend| {
            let in_the_clause = extend
                .redeclares
                .iter()
                .filter(|r| r.class_level)
                .map(|r| r.name.as_str());
            let mut names = in_the_body.iter().copied().chain(in_the_clause).peekable();
            names.peek()?;
            let base = lookup(registry, &extend.base, &package.name, &package.imports)?;
            names.find_map(|name| {
                // The declaration nearest to the package is the one replaced.
                let mut nearest: Option<(bool, String)> = None;
                with_bases(registry, base, 0, &mut |step| {
                    if nearest.is_some() {
                        return;
                    }
                    let alias = step.class_aliases.iter().find(|a| a.name == name);
                    let open = alias.map(|a| a.replaceable).or_else(|| {
                        registry
                            .get(format!("{}.{name}", step.name).as_str())
                            .map(|found| found.replaceable)
                    });
                    // One redeclared on the way without `replaceable` is
                    // closed from there on.
                    let open = open.or_else(|| {
                        let mut given = step.extends.iter().flat_map(|e| &e.redeclares);
                        given
                            .find(|r| r.class_level && r.name == name)
                            .map(|r| r.replaceable)
                    });
                    nearest = open.map(|open| (open, step.name.clone()));
                });
                nearest.filter(|(open, _)| !open).map(|(_, of)| {
                    format!(
                    "`{}` redeclares `{name}` of `{}`, and `{of}` does not declare it replaceable",
                    package.name, base.name
                )
                })
            })
        })
}

/// Refuse a redeclaration that has nothing to replace, that reaches
/// what a class keeps back, or that is written twice.
///
/// `B b(redeclare D q)` where `B` has no `q` was dropped without a
/// word, so a misspelt name left the default standing and the run gave
/// the number of the model nobody asked for.
pub(super) fn every_redeclaration_has_its_element(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if redeclares_unheld() {
        return Ok(());
    }
    let judge = |target: &ClassDef, redeclares: &[Redeclare], outside: bool| {
        for (nth, one) in redeclares.iter().enumerate() {
            let (found, of, name) = element_at(registry, target, &one.name);
            match found {
                Element::Missing => {
                    return Err(format!(
                        "`{}` redeclares `{}` of `{}`, and `{of}` declares no `{name}`",
                        class.name, one.name, target.name
                    ))
                }
                Element::KeptBack if outside => {
                    return Err(format!(
                        "`{}` redeclares `{name}` of `{}`, which keeps it `protected`",
                        class.name, target.name
                    ))
                }
                _ => {}
            }
            if redeclares[..nth].iter().any(|other| other.name == one.name) {
                return Err(format!(
                    "`{}` redeclares `{}` of `{}` twice",
                    class.name, one.name, target.name
                ));
            }
        }
        Ok(())
    };
    for component in class.components.iter().filter(|c| !c.redeclares.is_empty()) {
        if let Some(of) = settled(registry, class, class, &component.type_name, imports) {
            judge(of, &component.redeclares, true)?;
        }
    }
    let mut bases = Vec::new();
    for extend in &class.extends {
        let base = match extend.from_base {
            true => super::inheritance::inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, imports),
        };
        if let Some(base) = base {
            judge(base, &extend.redeclares, false)?;
        }
        bases.push(base);
    }
    // One written in the body replaces what the class inherits.
    let inherited = |name: &str| {
        bases.iter().any(|base| {
            base.is_none_or(|base| !matches!(element(registry, base, name), Element::Missing))
        })
    };
    let written = class
        .components
        .iter()
        .filter(|c| c.redeclaration)
        .map(|c| &c.name)
        .chain(
            class
                .class_aliases
                .iter()
                .filter(|a| a.redeclaration)
                .map(|a| &a.name),
        );
    for name in written {
        if !inherited(name) {
            return Err(format!(
                "`{}` redeclares `{name}`, which it does not inherit",
                class.name
            ));
        }
    }
    Ok(())
}

/// The name a dotted or subscripted reference starts from.
fn head(name: &str) -> &str {
    let name = name.split('.').next().unwrap_or(name);
    name.split('[').next().unwrap_or(name)
}

/// Visit a class and every class it extends, once each.
pub(super) fn with_bases(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    depth: usize,
    visit: &mut impl FnMut(&ClassDef),
) {
    visit(class);
    if depth > MAX_DEPTH {
        return;
    }
    for extend in &class.extends {
        let base = match extend.from_base {
            true => super::inheritance::inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        }
        .filter(|found| found.name != class.name);
        if let Some(base) = base {
            with_bases(registry, base, depth + 1, visit);
        }
    }
}

/// Every value a class writes: both sides of its equations, what its
/// connections join, the targets and values of its statements, the
/// conditions everything hangs on, and the values of its declarations.
///
/// One walk answers both questions here. What may not be reached needs
/// every place a name can be written; what settles an output is
/// forgiving by design, and a wider walk only makes it more so.
pub(super) fn every_value(class: &ClassDef, look: &mut impl FnMut(&Expr)) {
    for equation in class.equations.iter().chain(class.initial_equations.iter()) {
        look(&equation.lhs);
        look(&equation.rhs);
    }
    for (left, right) in &class.connects {
        look(left);
        look(right);
    }
    for (condition, _) in &class.asserts {
        look(condition);
    }
    for call in &class.calls {
        look(call);
    }
    for loop_ in &class.for_equations {
        bodies(loop_, look);
    }
    for branch in class.if_equations.iter().flat_map(|it| &it.branches) {
        branches(branch, look);
    }
    for clause in &class.when_clauses {
        when(clause, look);
    }
    for statement in class.algorithm.iter().chain(class.initial_algorithm.iter()) {
        written(statement, look);
    }
    for component in &class.components {
        for said in [
            &component.binding,
            &component.condition,
            &component.start,
            &component.min,
            &component.max,
        ]
        .into_iter()
        .flatten()
        .chain(&component.dimensions)
        {
            look(said);
        }
        for (_, value) in &component.modifiers {
            look(value);
        }
    }
}

/// The same, for a `for` equation and everything in its body.
fn bodies(loop_: &ForEquation, look: &mut impl FnMut(&Expr)) {
    if let Some(range) = &loop_.range {
        look(range);
    }
    for item in &loop_.body {
        match item {
            ForBody::Equation(equation) => {
                look(&equation.lhs);
                look(&equation.rhs);
            }
            ForBody::Connect(left, right) => {
                look(left);
                look(right);
            }
            ForBody::Assert(condition, _) => look(condition),
            ForBody::Nested(inside) => bodies(inside, look),
            ForBody::Branch(branch) => branch.branches.iter().for_each(|it| branches(it, look)),
        }
    }
}

/// The same, for one branch of an `if` equation.
fn branches(branch: &IfBranch, look: &mut impl FnMut(&Expr)) {
    if let Some(condition) = &branch.condition {
        look(condition);
    }
    for equation in &branch.equations {
        look(&equation.lhs);
        look(&equation.rhs);
    }
    for (left, right) in &branch.connects {
        look(left);
        look(right);
    }
    for (condition, _) in &branch.asserts {
        look(condition);
    }
    for call in &branch.calls {
        look(call);
    }
    for loop_ in &branch.loops {
        bodies(loop_, look);
    }
    for clause in &branch.whens {
        when(clause, look);
    }
}

/// The same, for what a `when` clause fires on and does.
fn when(clause: &WhenClause, look: &mut impl FnMut(&Expr)) {
    for branch in &clause.branches {
        look(&branch.condition);
        for action in &branch.actions {
            match action {
                WhenAction::Assign(name, value) | WhenAction::Reinit(name, value) => {
                    look(&Expr::Ref(name.clone()));
                    look(value);
                }
                WhenAction::TupleAssign(targets, value) => {
                    targets
                        .iter()
                        .flatten()
                        .for_each(|name| look(&Expr::Ref(name.clone())));
                    look(value);
                }
                // A call on its own reads its arguments.
                WhenAction::Call(_, args) => args.iter().for_each(&mut *look),
                // A check made at the event reads names like any
                // other expression, and reaching a protected one
                // across a component is refused the same way.
                WhenAction::Assert(condition, _) => look(condition),
                WhenAction::Loop(loop_) => bodies(loop_, look),
                WhenAction::Choice(taken) => {
                    taken.branches.iter().for_each(|it| branches(it, look))
                }
                WhenAction::Terminate(_) => {}
            }
        }
    }
}

/// The same, for a statement: what it assigns and what it assigns it.
fn written(statement: &Statement, look: &mut impl FnMut(&Expr)) {
    let mut target = |name: &str, subscripts: &[Expr]| {
        look(&Expr::Ref(name.to_string()));
        subscripts.iter().for_each(&mut *look);
    };
    match statement {
        Statement::Assign(name, subscripts, value) => {
            target(name, subscripts);
            look(value);
        }
        Statement::TupleAssign(targets, value) => {
            for (name, subscripts) in targets.iter().flatten() {
                target(name, subscripts);
            }
            look(value);
        }
        Statement::If(taken) | Statement::When(taken) => {
            for branch in taken {
                if let Some(condition) = &branch.condition {
                    look(condition);
                }
                branch.body.iter().for_each(|inside| written(inside, look));
            }
        }
        Statement::For(_, range, body) => {
            if let Some(range) = range {
                look(range);
            }
            body.iter().for_each(|inside| written(inside, look));
        }
        Statement::While(condition, body) => {
            look(condition);
            body.iter().for_each(|inside| written(inside, look));
        }
        Statement::Assert(condition, _) => look(condition),
        Statement::Call(_, args) => args.iter().for_each(&mut *look),
        Statement::Break | Statement::Return => {}
    }
}

/// Whether the variable of a loop and an input of a function may be
/// assigned to: `OXIDELICA_ASSIGNMENTS_UNHELD=1`, as before.
pub(super) fn assignments_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_ASSIGNMENTS_UNHELD").is_some())
}

/// Refuse an algorithm that assigns the variable of the loop it stands in
/// (11.2.2), or an input of the function it is the body of: those are
/// read-only once bound (12.2). Both were let through with the number the
/// assignment made.
pub(super) fn only_what_may_be_assigned_is(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
) -> Result<(), String> {
    fn of_body<'s>(
        body: &'s [Statement],
        counting: &mut Vec<&'s str>,
        assigned: &mut impl FnMut(&'s str, &[&'s str]) -> Result<(), String>,
    ) -> Result<(), String> {
        for statement in body {
            match statement {
                Statement::Assign(name, _, _) => assigned(name, counting)?,
                Statement::TupleAssign(targets, _) => {
                    for (name, _) in targets.iter().flatten() {
                        assigned(name, counting)?;
                    }
                }
                Statement::If(branches) | Statement::When(branches) => {
                    for branch in branches {
                        of_body(&branch.body, counting, assigned)?;
                    }
                }
                Statement::For(variable, _, inside) => {
                    counting.push(variable);
                    of_body(inside, counting, assigned)?;
                    counting.pop();
                }
                Statement::While(_, inside) => of_body(inside, counting, assigned)?,
                Statement::Assert(..)
                | Statement::Call(..)
                | Statement::Break
                | Statement::Return => {}
            }
        }
        Ok(())
    }
    let inherited = std::cell::OnceCell::new();
    let is_an_input = |name: &str| {
        let head = name.split('.').next().unwrap_or(name);
        match class.components.iter().find(|held| held.name == head) {
            Some(held) => held.causality == Causality::Input,
            None if class.extends.is_empty() => false,
            None => inherited
                .get_or_init(|| super::inlining::function_components(registry, class, 0))
                .iter()
                .any(|held| held.name == head && held.causality == Causality::Input),
        }
    };
    let mut assigned = |name: &str, counting: &[&str]| {
        if counting.contains(&name) {
            return Err(format!(
                "`{}` assigns `{name}`, the variable of the loop around the assignment",
                class.name
            ));
        }
        if class.kind == ClassKind::Function && is_an_input(name) {
            return Err(format!(
                "`{}` assigns its input `{name}`, which may only be read",
                class.name
            ));
        }
        Ok(())
    };
    of_body(&class.algorithm, &mut Vec::new(), &mut assigned)?;
    of_body(&class.initial_algorithm, &mut Vec::new(), &mut assigned)
}

/// Every statement of a body, those inside others too. What a `when`
/// holds is left out where it is not asked for.
pub(super) fn statements_of(
    body: &[Statement],
    with_whens: bool,
    look: &mut impl FnMut(&Statement),
) {
    for statement in body {
        look(statement);
        match statement {
            Statement::When(_) if !with_whens => {}
            Statement::If(taken) | Statement::When(taken) => taken
                .iter()
                .for_each(|branch| statements_of(&branch.body, with_whens, look)),
            Statement::For(_, _, body) | Statement::While(_, body) => {
                statements_of(body, with_whens, look)
            }
            _ => {}
        }
    }
}

/// Refuse an `input` of a model or block that nothing settles.
///
/// An input is what a class asks to be given: by a value on its own
/// declaration, by a modifier from whoever holds the class, by an
/// equation there, or by a connection. `unsupplied` names the ones the
/// first two did not settle, so what is left is to ask whether the
/// flat model speaks of them at all.
///
/// Speaking of one is enough. Nothing here works out which side of an
/// equation settles what, so the only thing refused is an input the
/// whole model never mentions - one equation missing, in a model that
/// would otherwise come up short without saying why.
pub(super) fn every_input_is_given_a_value(
    unsupplied: &[(String, String)],
    model: &Model,
) -> Result<(), String> {
    // The model itself has nothing outside it to be given anything by,
    // and whether it comes out balanced is the whole model's question
    // rather than a class's.
    let asked: Vec<&(String, String)> = unsupplied
        .iter()
        .filter(|(instance, _)| !instance.is_empty())
        .collect();
    if asked.is_empty() {
        return Ok(());
    }
    // Where each name is spoken of, by the instance whose equation
    // speaks. A class reading its own input settles nothing - that is
    // what asking for one means - so where the speaking happened is
    // the whole question.
    let mut spoken: HashMap<&str, Vec<&str>> = HashMap::new();
    let held_aside = model
        .conditional
        .iter()
        .flat_map(|conditional| &conditional.branches)
        .flatten();
    for equation in model
        .equations
        .iter()
        .chain(model.initial_equations.iter())
        .chain(held_aside)
    {
        let mut names = Vec::new();
        equation.lhs.collect_refs(&mut names);
        equation.rhs.collect_refs(&mut names);
        for name in names {
            spoken.entry(name).or_default().push(&equation.origin);
        }
    }
    // What a `when` does at an event settles as much as an equation
    // does, and it carries the instance that wrote it for the same
    // reason. What a connection came to carries none, and settles from
    // outside as far as this is concerned.
    for clause in &model.when_clauses {
        for branch in &clause.branches {
            let mut names = Vec::new();
            branch.condition.collect_refs(&mut names);
            for action in &branch.actions {
                match action {
                    WhenAction::Assign(name, value) | WhenAction::Reinit(name, value) => {
                        names.push(name);
                        value.collect_refs(&mut names);
                    }
                    WhenAction::TupleAssign(targets, value) => {
                        names.extend(targets.iter().flatten().map(String::as_str));
                        value.collect_refs(&mut names);
                    }
                    _ => {}
                }
            }
            for name in names {
                spoken.entry(name).or_default().push(&clause.origin);
            }
        }
    }

    let settled = |instance: &str, name: &str| {
        spoken.get(name).is_some_and(|origins| {
            origins
                .iter()
                .any(|origin| *origin != instance && !origin.starts_with(&format!("{instance}.")))
        })
    };
    match asked
        .iter()
        .find(|(instance, name)| !settled(instance, name))
    {
        None => Ok(()),
        Some((_, name)) => Err(format!(
            "`{name}` is an `input` and nothing gives it a value: an input is settled by a \
             value on its own declaration, by a modifier or an equation from the class \
             holding it, or by a connection, and none of those is written here"
        )),
    }
}

/// Refuse a `Real` where a class asks for a place or a literal of an
/// enumeration, and an enumeration where it asks for a number (6.7, 10.5).
///
/// Asked before flattening, since an enumeration is an `Integer` from
/// there on and a parameter is its value. Only a name with nothing in it
/// to resolve but the declaration beside it is judged.
/// `OXIDELICA_KINDS_UNSEEN` takes them as before.
pub(super) fn every_value_is_of_its_kind(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if std::env::var_os("OXIDELICA_KINDS_UNSEEN").is_some() {
        return Ok(());
    }
    let enumeration = |name: &str| {
        lookup(registry, name, &class.name, imports).filter(|found| !found.enumeration.is_empty())
    };
    for component in &class.components {
        let (name, Some(value)) = (&component.name, &component.binding) else {
            continue;
        };
        let wanted = &component.type_name;
        match value {
            Expr::Number(_) | Expr::Bool(_) => {
                if let Some(of) = enumeration(wanted) {
                    return Err(format!(
                        "`{name}` is of the enumeration `{}` and is given a value that is \
                         none of its literals",
                        of.name
                    ));
                }
            }
            Expr::Ref(written) if matches!(wanted.as_str(), "Real" | "Integer" | "Boolean") => {
                let literal = written.rsplit_once('.').and_then(|(of, literal)| {
                    enumeration(of).filter(|of| of.enumeration.iter().any(|one| one == literal))
                });
                if literal.is_some() {
                    return Err(format!(
                        "`{name}` is {wanted} and `{written}` a literal of an enumeration; \
                         use `Integer()`"
                    ));
                }
            }
            // `E.a` and `F.a` are the same ordinal further on.
            Expr::Ref(written) => {
                let given = written.rsplit_once('.').and_then(|(of, literal)| {
                    enumeration(of).filter(|of| of.enumeration.iter().any(|one| one == literal))
                });
                if let (Some(given), Some(of)) = (given, enumeration(wanted)) {
                    if given.enumeration != of.enumeration || given.name != of.name {
                        return Err(format!(
                            "`{name}` is of the enumeration `{}` and `{written}` a literal of `{}`",
                            of.name, given.name
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    let mut misfit = None;
    every_value(class, &mut |expr| {
        expr.for_each(&mut |inside| {
            if let (None, Expr::Call(called, given)) = (&misfit, inside) {
                misfit = lookup(registry, called, &class.name, imports)
                    .and_then(|function| argument_misfit(function, given));
            }
        });
    });
    if let Some(why) = misfit {
        return Err(why);
    }
    // A continuous one is read at the run, by asking which place it
    // names, and is left to that.
    let reals: Vec<&str> = class
        .components
        .iter()
        .filter(|c| c.type_name == "Real" && c.dimensions.is_empty())
        .filter(|c| {
            matches!(
                c.variability,
                Variability::Parameter | Variability::Constant
            )
        })
        .map(|c| c.name.as_str())
        .collect();
    if reals.is_empty() {
        return Ok(());
    }
    // A loop's own index hides a declaration of the same name.
    let mut hidden: Vec<String> = Vec::new();
    let mut real_place = None;
    every_value(class, &mut |expr| {
        expr.for_each(&mut |inside| match inside {
            Expr::Comprehension(_, index, _) => hidden.push(index.clone()),
            Expr::Index(_, places) => {
                for place in places {
                    if let Expr::Ref(name) = place {
                        if real_place.is_none() && reals.contains(&name.as_str()) {
                            real_place = Some(name.clone());
                        }
                    }
                }
            }
            _ => {}
        });
    });
    match real_place.filter(|name| !hidden.contains(name) && !a_loop_counts(class, name)) {
        Some(name) => Err(format!(
            "`{name}` is Real and stands as a subscript of `{}`, where an Integer is wanted; \
             use `integer()`",
            class.name
        )),
        None => Ok(()),
    }
}

/// Why a literal argument does not fit the input it is given to: a
/// fraction for an `Integer`, or a list of another length. What is not
/// a literal is left to the reading that knows its value.
fn argument_misfit(function: &ClassDef, given: &[Expr]) -> Option<String> {
    if function.kind != ClassKind::Function || !function.extends.is_empty() {
        return None;
    }
    let inputs = function
        .components
        .iter()
        .filter(|c| c.causality == Causality::Input);
    inputs.zip(given).find_map(|(input, value)| {
        let place = format!("the input `{}` of `{}`", input.name, function.name);
        match (value, input.dimensions.as_slice()) {
            (Expr::Number(value), []) if input.type_name == "Integer" && value.fract() != 0.0 => {
                Some(format!("{place} is an Integer and is given {value}"))
            }
            (Expr::Array(values), [Expr::Number(wanted)])
                if values.iter().all(|one| matches!(one, Expr::Number(_)))
                    && values.len() as f64 != *wanted =>
            {
                Some(format!(
                    "{place} has {wanted} elements and is given {}",
                    values.len()
                ))
            }
            _ => None,
        }
    })
}

/// Whether a loop of this class counts with `name`.
fn a_loop_counts(class: &ClassDef, name: &str) -> bool {
    fn of_equation(loop_: &ForEquation, name: &str) -> bool {
        loop_.variable == name
            || loop_.body.iter().any(|item| match item {
                ForBody::Nested(inside) => of_equation(inside, name),
                ForBody::Branch(inside) => inside.branches.iter().any(|it| of_branch(it, name)),
                _ => false,
            })
    }
    fn of_branch(branch: &IfBranch, name: &str) -> bool {
        branch.loops.iter().any(|it| of_equation(it, name))
    }
    fn of_statement(statement: &Statement, name: &str) -> bool {
        match statement {
            Statement::For(index, _, body) => {
                index == name || body.iter().any(|inside| of_statement(inside, name))
            }
            Statement::While(_, body) => body.iter().any(|inside| of_statement(inside, name)),
            Statement::If(branches) | Statement::When(branches) => branches
                .iter()
                .any(|it| it.body.iter().any(|inside| of_statement(inside, name))),
            _ => false,
        }
    }
    class
        .for_equations
        .iter()
        .any(|loop_| of_equation(loop_, name))
        || class
            .if_equations
            .iter()
            .flat_map(|it| &it.branches)
            .any(|it| of_branch(it, name))
        || class
            .algorithm
            .iter()
            .chain(&class.initial_algorithm)
            .any(|statement| of_statement(statement, name))
}

/// The first reach into something kept back that this expression
/// makes, as the component reached into and the member named.
fn reaching(
    expr: &Expr,
    kept_back: &mut impl FnMut(&str, &str) -> bool,
) -> Option<(String, String)> {
    let mut found: Option<(String, String)> = None;
    expr.for_each(&mut |inside| {
        // `m.inertia` is one name with a dot in it; `m[1].inertia` is
        // a member of something subscripted, and both reach the same
        // way.
        let reach = match inside {
            Expr::Ref(name) => name
                .split_once('.')
                .map(|(of, member)| (of, member.split('.').next().unwrap_or(member))),
            Expr::Member(base, member) => {
                let mut base = base.as_ref();
                while let Expr::Index(of, _) = base {
                    base = of.as_ref();
                }
                match base {
                    Expr::Ref(name) if !name.contains('.') => {
                        Some((name.as_str(), member.as_str()))
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some((of, member)) = reach {
            if found.is_none() && kept_back(of, member) {
                found = Some((of.to_string(), member.to_string()));
            }
        }
    });
    found
}

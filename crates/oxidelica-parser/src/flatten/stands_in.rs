//! Whether one class may stand where another was declared: the interface
//! rules of sections 6.4 and 6.6, asked where a redeclaration replaces
//! something.
//!
//! A class that extends the other is taken at once. Otherwise the two are
//! compared by what they declare, and a refusal names the member that
//! does not fit. What cannot be resolved here is not judged: a type
//! reached through a name that may itself be replaced means whatever the
//! replacement makes it.

use super::*;

/// How deep the types of members are followed.
const MAX_MEMBER_DEPTH: usize = 8;

/// Whether a redeclaration is held to the interface it replaces.
///
/// `OXIDELICA_REPLACED_UNSEEN` gives back the reading where only an
/// `extends` counts under a `constrainedby`, and nothing is asked where
/// none is written.
pub(super) fn judged_by_members() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_REPLACED_UNSEEN").is_none())
}

/// A declaration and the class that wrote it, in whose terms it reads.
struct Member<'a> {
    component: &'a Component,
    written_in: &'a ClassDef,
    /// Whether a clause on the way redeclares it, which leaves its type
    /// to that clause.
    replaced: bool,
}

/// Why `candidate` may not stand where `wanted` was declared, or `None`
/// where it may. `given` holds the inputs of a function that the
/// redeclaration fills in, `taken` those the replaced alias did.
pub(super) fn misfit(
    registry: &HashMap<&str, &ClassDef>,
    candidate: &str,
    wanted: &str,
    given: &[(String, Expr)],
    taken: &[(String, Expr)],
) -> Option<String> {
    if extends_class(registry, candidate, wanted, 0) {
        return None;
    }
    let (Some(new), Some(old)) = (registry.get(candidate), registry.get(wanted)) else {
        return None;
    };
    if old.kind == ClassKind::Function && new.kind == ClassKind::Function {
        return function_misfit(registry, new, old, given, taken);
    }
    class_misfit(registry, new, old, 0)
}

/// Whether the two kinds of class may stand for each other.
fn same_kind(new: ClassKind, old: ClassKind) -> bool {
    new == old || (new.is_model() && old.is_model())
}

/// 6.4: every public member of the one wanted is there, public, and of a
/// type that fits.
fn class_misfit(
    registry: &HashMap<&str, &ClassDef>,
    new: &ClassDef,
    old: &ClassDef,
    depth: usize,
) -> Option<String> {
    if depth > MAX_MEMBER_DEPTH || extends_class(registry, &new.name, &old.name, 0) {
        return None;
    }
    if !same_kind(new.kind, old.kind) {
        return Some(format!(
            "`{}` is a {} and `{}` a {}",
            new.name,
            kind_word(new.kind),
            old.name,
            kind_word(old.kind)
        ));
    }
    // A type is judged by what it comes down to, having no members.
    if new.kind == ClassKind::Type && !constraints_unmet() {
        let (Some(had), Some(asked)) = (comes_to(registry, new), comes_to(registry, old)) else {
            return None;
        };
        return (had != asked).then(|| {
            format!(
                "`{}` is of `{had}` and `{}` of `{asked}`",
                new.name, old.name
            )
        });
    }
    // A bus holds what is connected to it rather than what it declares.
    if new.expandable || old.expandable {
        return None;
    }
    let (have, want) = (members(registry, new, 0)?, members(registry, old, 0)?);
    for wanted in &want {
        let name = &wanted.component.name;
        if wanted.component.protected {
            continue;
        }
        let Some(held) = have.iter().find(|m| m.component.name == *name) else {
            return Some(format!("it has no `{name}`, which `{}` declares", old.name));
        };
        if held.component.protected {
            return Some(format!("its `{name}` is protected"));
        }
        if let Some(why) = member_misfit(registry, held, wanted, depth) {
            return Some(format!("its `{name}` {why}"));
        }
    }
    if old.kind != ClassKind::Package {
        return None;
    }
    // What a package offers is its classes as much as its constants. The
    // registry is walked for them, which a package that extends the one
    // wanted never comes to.
    let have = classes_of(registry, new, 0)?;
    let mut want: Vec<_> = classes_of(registry, old, 0)?.into_iter().collect();
    want.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, wanted) in want {
        match (have.get(&name), wanted) {
            (None, _) => {
                return Some(format!("it has no `{name}`, which `{}` declares", old.name));
            }
            (Some(Some(held)), Some(wanted))
                if held.kind == ClassKind::Function
                    && wanted.kind == ClassKind::Function
                    && !extends_class(registry, &held.name, &wanted.name, 0) =>
            {
                if let Some(why) = function_misfit(registry, held, wanted, &[], &[]) {
                    return Some(format!("its `{name}` does not fit: {why}"));
                }
            }
            _ => {}
        }
    }
    None
}

/// The public classes a package holds, its bases' first, by their short
/// names. An alias has a name and no class of its own.
fn classes_of<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    package: &ClassDef,
    depth: usize,
) -> Option<HashMap<String, Option<&'a ClassDef>>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut out = HashMap::new();
    for extend in &package.extends {
        let base = lookup(registry, &extend.base, &package.name, &package.imports)
            .filter(|found| found.name != package.name)?;
        out.extend(classes_of(registry, base, depth + 1)?);
    }
    for (name, class) in registry {
        if let Some(short) = name
            .strip_prefix(package.name.as_str())
            .and_then(|rest| rest.strip_prefix('.'))
            .filter(|short| !short.contains('.') && !class.protected)
        {
            out.insert(short.to_string(), Some(*class));
        }
    }
    for alias in &package.class_aliases {
        out.entry(alias.name.clone()).or_insert(None);
    }
    Some(out)
}

/// 6.6: the inputs and the outputs of the function wanted come first, by
/// the same names and in the same order, and an input beyond them has a
/// value of its own.
fn function_misfit(
    registry: &HashMap<&str, &ClassDef>,
    new: &ClassDef,
    old: &ClassDef,
    given: &[(String, Expr)],
    taken: &[(String, Expr)],
) -> Option<String> {
    let filled = |by: &[(String, Expr)], name: &str| by.iter().any(|(known, _)| known == name);
    let (have, want) = (members(registry, new, 0)?, members(registry, old, 0)?);
    for (side, word) in [(Causality::Input, "input"), (Causality::Output, "output")] {
        let of = |all: &[Member<'_>], by: &[(String, Expr)]| -> Vec<usize> {
            (0..all.len())
                .filter(|at| {
                    let c = all[*at].component;
                    c.causality == side && !filled(by, &c.name)
                })
                .collect()
        };
        let (mine, asked) = (of(&have, given), of(&want, taken));
        for (at, index) in asked.iter().enumerate() {
            let wanted = &want[*index];
            let name = &wanted.component.name;
            let Some(held) = mine.get(at).map(|index| &have[*index]) else {
                return Some(format!("it has no {word} `{name}`"));
            };
            if held.component.name != *name {
                return Some(format!(
                    "its {word} number {} is `{}` where `{}` has `{name}`",
                    at + 1,
                    held.component.name,
                    old.name
                ));
            }
            if let Some(why) = member_misfit(registry, held, wanted, 0) {
                return Some(format!("its {word} `{name}` {why}"));
            }
        }
        if side == Causality::Input {
            if let Some(extra) = mine[asked.len()..]
                .iter()
                .map(|index| have[*index].component)
                .find(|c| c.binding.is_none())
            {
                return Some(format!(
                    "its input `{}` has no value and `{}` does not take one",
                    extra.name, old.name
                ));
            }
        }
    }
    None
}

/// Why one member does not fit where another is wanted.
fn member_misfit(
    registry: &HashMap<&str, &ClassDef>,
    held: &Member<'_>,
    wanted: &Member<'_>,
    depth: usize,
) -> Option<String> {
    let (new, old) = (held.component, wanted.component);
    if new.flow != old.flow || new.stream != old.stream {
        return Some("differs in `flow` or `stream`".to_string());
    }
    if new.causality != old.causality && old.causality != Causality::None {
        return Some("differs in `input` or `output`".to_string());
    }
    if moves(new.variability) > moves(old.variability) {
        return Some(format!(
            "is a {} where a {} is wanted",
            variability_word(new.variability),
            variability_word(old.variability)
        ));
    }
    if held.replaced || wanted.replaced {
        return None;
    }
    let (mine, asked) = (settled(registry, held)?, settled(registry, wanted)?);
    if mine.sizes.len() != asked.sizes.len() {
        return Some(format!(
            "has {} dimensions where {} are wanted",
            mine.sizes.len(),
            asked.sizes.len()
        ));
    }
    for (a, b) in mine.sizes.iter().zip(&asked.sizes) {
        if let (Expr::Number(a), Expr::Number(b)) = (a, b) {
            if a != b {
                return Some(format!("has size {a} where {b} is wanted"));
            }
        }
    }
    match (mine.of, asked.of) {
        (Of::Plain(a), Of::Plain(b)) if a != b => {
            Some(format!("is of type {a} where {b} is wanted"))
        }
        (Of::Plain(_), Of::Plain(_)) => None,
        (Of::Class(a), Of::Class(b)) => {
            if !a.enumeration.is_empty() || !b.enumeration.is_empty() {
                return (a.enumeration != b.enumeration)
                    .then(|| format!("is of `{}` where `{}` is wanted", a.name, b.name));
            }
            class_misfit(registry, a, b, depth + 1).map(|why| format!("does not fit: {why}"))
        }
        (Of::Plain(a), Of::Class(b)) => {
            Some(format!("is of type {a} where `{}` is wanted", b.name))
        }
        (Of::Class(a), Of::Plain(b)) => Some(format!("is of `{}` where {b} is wanted", a.name)),
    }
}

/// Why a redeclaration may not stand for a variable, or `None` where it
/// may. Two classes are left to the judgement by members, and this one
/// speaks where either of the two is a predefined type or an alias of
/// one. A prefix the redeclaration leaves out is the declaration's.
pub(super) fn variable_misfit(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    component: &Component,
    redeclare: &Redeclare,
) -> Option<String> {
    if !judged_by_members() {
        return None;
    }
    let mut new = component.clone();
    super::inheritance::take_prefixes(&mut new, redeclare);
    new.type_name = redeclare.type_name.clone();
    let member = |component| Member {
        component,
        written_in: class,
        replaced: false,
    };
    let (held, wanted) = (member(&new), member(component));
    // An enumeration holds no members to be judged by either.
    let plain = |member| match settled(registry, member).map(|on| on.of) {
        Some(Of::Plain(_)) => true,
        Some(Of::Class(of)) => !of.enumeration.is_empty() && !inputs_unheld(),
        None => false,
    };
    match plain(&held) || plain(&wanted) {
        true => member_misfit(registry, &held, &wanted, 0),
        false => None,
    }
}

/// The predefined type a type comes down to, or the literals of an
/// enumeration, which are all there is to tell one from another by.
fn comes_to(registry: &HashMap<&str, &ClassDef>, of: &ClassDef) -> Option<String> {
    let mut at = of;
    for _ in 0..MAX_DEPTH {
        if !at.enumeration.is_empty() {
            return Some(format!("enumeration({})", at.enumeration.join(", ")));
        }
        let (target, _) = at.alias_of.as_ref()?;
        if matches!(target.as_str(), "Real" | "Integer" | "Boolean" | "String") {
            return Some(target.clone());
        }
        at = lookup(registry, target, &at.name, &at.imports).filter(|next| next.name != at.name)?;
    }
    None
}

/// Whether a default is let miss the class written after its
/// `constrainedby`, that class let be one nobody declares, and a class
/// that is not `replaceable` let be replaced:
/// `OXIDELICA_CONSTRAINTS_UNMET=1`, the old reading.
pub(crate) fn constraints_unmet() -> bool {
    static UNMET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNMET.get_or_init(|| std::env::var_os("OXIDELICA_CONSTRAINTS_UNMET").is_some())
}

/// Refuse a declaration that does not meet its own `constrainedby`
/// (7.3.2). Only a replacement was asked, so a default of another
/// interface ran, and a misspelt constraint was never looked for.
pub(super) fn every_default_meets_its_constraint(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if constraints_unmet() {
        return Ok(());
    }
    let components = class.components.iter().filter(|c| !c.redeclaration);
    let components = components
        .filter_map(|c| Some((&c.name, &c.type_name, c.constrained_by.as_ref()?, &[][..])));
    let aliases = class.class_aliases.iter().filter(|a| !a.redeclaration);
    let aliases = aliases.filter_map(|a| {
        Some((
            &a.name,
            &a.target,
            a.constrained_by.as_ref()?,
            &a.modifiers[..],
        ))
    });
    for (name, default, constraint, given) in components.chain(aliases) {
        if is_primitive(constraint) || is_primitive(default) {
            continue;
        }
        let Some(asked) = lookup(registry, constraint, &class.name, imports) else {
            return Err(format!(
                "unknown constraining class `{constraint}` of `{name}`"
            ));
        };
        // The declaration as it was written, whatever stands there now.
        let Some(stands) = lookup(registry, default, &class.name, &class.imports) else {
            continue;
        };
        super::inheritance::meets_constraint(registry, &stands.name, &asked.name, name, given)?;
    }
    Ok(())
}

/// Whether an input a replacement brings along is let go unconnected,
/// and one enumeration stands for another:
/// `OXIDELICA_INPUTS_UNHELD=1`, the old reading.
fn inputs_unheld() -> bool {
    static UNHELD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNHELD.get_or_init(|| std::env::var_os("OXIDELICA_INPUTS_UNHELD").is_some())
}

/// Refuse a component redeclared inside another by a class that brings
/// an input the declared one has not (6.5). Nothing can be connected to
/// it there, and it would stand at its start for the whole run. A
/// component that is inherited may be connected by who extends, so a
/// redeclaration written in an `extends` clause is asked only of what
/// lies deeper than the base itself.
pub(super) fn every_replacement_is_connected(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    imports: &[(String, String)],
) -> Result<(), String> {
    if inputs_unheld() {
        return Ok(());
    }
    let inside = class.components.iter().flat_map(|component| {
        let of = lookup(registry, &component.type_name, &class.name, imports);
        component
            .redeclares
            .iter()
            .filter_map(move |r| Some((of?, r)))
    });
    let deeper = class
        .extends
        .iter()
        .filter(|e| !e.from_base)
        .flat_map(|extend| {
            let of = lookup(registry, &extend.base, &class.name, imports);
            extend
                .redeclares
                .iter()
                .filter(|r| r.name.contains('.'))
                .filter_map(move |r| Some((of?, r)))
        });
    for (of, redeclare) in inside.chain(deeper).filter(|(_, r)| !r.class_level) {
        let Some(new) = lookup(registry, &redeclare.type_name, &class.name, imports) else {
            continue;
        };
        let Some(old) = declared_at(registry, of, &redeclare.name) else {
            continue;
        };
        if let Some(input) = input_beyond(registry, new, old, &redeclare.modifiers) {
            return Err(format!(
                "`{}` cannot replace `{}`: its input `{input}` is not in `{}` and has no value, \
                 and nothing can be connected to it there",
                redeclare.type_name, redeclare.name, old.name
            ));
        }
    }
    Ok(())
}

/// The class a replacement of the component at the end of a path is held
/// to, or `None` where it cannot be told from here.
fn declared_at<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &'a ClassDef,
    path: &str,
) -> Option<&'a ClassDef> {
    let mut at = class;
    let mut rest = Some(path);
    while let Some(asked) = rest {
        let (name, below) = match asked.split_once('.') {
            Some((name, below)) => (name, Some(below)),
            None => (asked, None),
        };
        let held = members(registry, at, 0)?
            .into_iter()
            .find(|m| m.component.name == name && !m.replaced)?;
        let declared = match (&held.component.constrained_by, below) {
            (Some(constraint), None) => constraint,
            _ => &held.component.type_name,
        };
        let within = held.written_in;
        if may_be_replaced(registry, declared, &within.name) {
            return None;
        }
        at = lookup(registry, declared, &within.name, &within.imports)?;
        rest = below;
    }
    Some(at)
}

/// The first public input a model has beyond another's members and that
/// nothing gives a value to. One that may be absent is not judged.
fn input_beyond(
    registry: &HashMap<&str, &ClassDef>,
    new: &ClassDef,
    old: &ClassDef,
    given: &[(String, Expr)],
) -> Option<String> {
    if !new.kind.is_model() || !old.kind.is_model() {
        return None;
    }
    let (have, want) = (members(registry, new, 0)?, members(registry, old, 0)?);
    have.iter()
        .filter(|held| {
            let c = held.component;
            !c.protected
                && c.scope != Scope::Outer
                && c.condition.is_none()
                && !want.iter().any(|m| m.component.name == c.name)
                && !given.iter().any(|(name, _)| *name == c.name)
        })
        .find(|held| takes_a_value(registry, held, 0))
        .map(|held| held.component.name.clone())
}

/// Whether a member is an input without a value, by its own prefix, by
/// the connector it is an alias of, or by what that connector holds.
fn takes_a_value(registry: &HashMap<&str, &ClassDef>, member: &Member<'_>, depth: usize) -> bool {
    let component = member.component;
    let lengths_known = component
        .dimensions
        .iter()
        .all(|d| matches!(d, Expr::Number(n) if *n > 0.0));
    if component.binding.is_some() || member.replaced || !lengths_known || depth > MAX_MEMBER_DEPTH
    {
        return false;
    }
    if component.causality == Causality::Input {
        return true;
    }
    let mut name = component.type_name.clone();
    let mut within = member.written_in;
    for _ in 0..MAX_DEPTH {
        if is_primitive(&name) || may_be_replaced(registry, &name, &within.name) {
            return false;
        }
        let Some(class) = lookup(registry, &name, &within.name, &within.imports) else {
            return false;
        };
        if class.kind != ClassKind::Connector {
            return false;
        }
        if class.alias_causality == Causality::Input {
            return true;
        }
        let Some((base, _)) = &class.alias_of else {
            return members(registry, class, 0)
                .is_some_and(|all| all.iter().any(|m| takes_a_value(registry, m, depth + 1)));
        };
        name = base.clone();
        within = class;
    }
    false
}

/// What a type comes to once its aliases are followed.
enum Of<'a> {
    Plain(String),
    Class(&'a ClassDef),
}

/// A type followed to its end, with every dimension met on the way.
struct Settled<'a> {
    of: Of<'a>,
    sizes: Vec<Expr>,
}

/// The type of a member, or `None` where it cannot be told from here.
fn settled<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    member: &Member<'_>,
) -> Option<Settled<'a>> {
    let mut sizes = member.component.dimensions.clone();
    let mut name = member.component.type_name.clone();
    let mut scope = member.written_in.name.clone();
    let mut imports = member.written_in.imports.clone();
    for _ in 0..MAX_DEPTH {
        if is_primitive(&name) {
            return Some(Settled {
                of: Of::Plain(name),
                sizes,
            });
        }
        if may_be_replaced(registry, &name, &scope) {
            return None;
        }
        let class = lookup(registry, &name, &scope, &imports)?;
        sizes.extend(class.alias_dimensions.iter().cloned());
        let Some((base, _)) = &class.alias_of else {
            // `type T extends Real` and its like hold no base class to
            // compare, so nothing is said of them.
            if class.kind == ClassKind::Type && class.enumeration.is_empty() {
                return None;
            }
            return Some(Settled {
                of: Of::Class(class),
                sizes,
            });
        };
        name = base.clone();
        scope = class.name.clone();
        imports = class.imports.clone();
    }
    None
}

/// Whether the first part of a name is a replaceable alias of a class
/// around the place it is written in.
fn may_be_replaced(registry: &HashMap<&str, &ClassDef>, name: &str, scope: &str) -> bool {
    let head = name.split('.').next().unwrap_or(name);
    let mut at = Some(scope);
    while let Some(here) = at {
        if let Some(class) = registry.get(here) {
            if replaceable_here(registry, class, head, 0) {
                return true;
            }
        }
        at = here.rsplit_once('.').map(|(up, _)| up);
    }
    false
}

/// Whether a class or a base of it names a replaceable alias `head`.
fn replaceable_here(
    registry: &HashMap<&str, &ClassDef>,
    class: &ClassDef,
    head: &str,
    depth: usize,
) -> bool {
    depth <= MAX_DEPTH
        && (class
            .class_aliases
            .iter()
            .any(|alias| alias.name == head && (alias.replaceable || alias.redeclaration))
            || class.extends.iter().any(|extend| {
                lookup(registry, &extend.base, &class.name, &class.imports)
                    .is_some_and(|base| replaceable_here(registry, base, head, depth + 1))
            }))
}

/// Everything a class declares, its bases' first, or `None` where a base
/// cannot be found.
fn members<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    class: &'a ClassDef,
    depth: usize,
) -> Option<Vec<Member<'a>>> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut out: Vec<Member<'a>> = Vec::new();
    for extend in &class.extends {
        let base = match extend.from_base {
            true => inherited_class(registry, class, &extend.base, 0),
            false => lookup(registry, &extend.base, &class.name, &class.imports),
        }
        .filter(|found| found.name != class.name)?;
        for mut member in members(registry, base, depth + 1)? {
            let name = &member.component.name;
            if extend
                .broken
                .iter()
                .any(|gone| matches!(gone, Deselect::Component(c) if c == name))
            {
                continue;
            }
            member.replaced |= extend.redeclares.iter().any(|r| r.name == *name);
            out.push(member);
        }
    }
    for component in &class.components {
        let own = Member {
            component,
            written_in: class,
            replaced: false,
        };
        match out.iter().position(|m| m.component.name == component.name) {
            Some(at) => out[at] = own,
            None => out.push(own),
        }
    }
    Some(out)
}

/// How far a variability may move: a constant the least.
fn moves(variability: Variability) -> u8 {
    match variability {
        Variability::Constant => 0,
        Variability::Parameter => 1,
        Variability::Discrete => 2,
        Variability::Continuous => 3,
    }
}

/// What a variability is called in a refusal.
fn variability_word(variability: Variability) -> &'static str {
    match variability {
        Variability::Constant => "constant",
        Variability::Parameter => "parameter",
        Variability::Discrete => "discrete variable",
        Variability::Continuous => "continuous variable",
    }
}

/// What a kind of class is called in a refusal.
pub(super) fn kind_word(kind: ClassKind) -> &'static str {
    match kind {
        ClassKind::Model => "model",
        ClassKind::Block => "block",
        ClassKind::Connector => "connector",
        ClassKind::Record => "record",
        ClassKind::Function => "function",
        ClassKind::Package => "package",
        ClassKind::Type => "type",
    }
}

/// What a class is given by a `constrainedby`, or why it misses it.
type Given = Result<Vec<(String, Expr)>, String>;

thread_local! {
    /// The classes a package puts over a base's class that has a
    /// `constrainedby`, while the registry stands.
    pub(super) static CONSTRAINED: std::cell::RefCell<Option<HashMap<String, Given>>> =
        const { std::cell::RefCell::new(None) };
}

/// What the `constrainedby` of the class it stands over gives a class
/// redeclared in the body of a package, and whether it meets that class
/// at all (7.3.2). Worked out once for every package together, since few
/// packages have one.
pub(super) fn given_by_the_package(registry: &HashMap<&str, &ClassDef>, class: &ClassDef) -> Given {
    let known = |held: &HashMap<String, Given>| match held.is_empty() {
        true => Ok(Vec::new()),
        false => held.get(&class.name).cloned().unwrap_or(Ok(Vec::new())),
    };
    if let Some(given) = CONSTRAINED.with(|held| held.borrow().as_ref().map(known)) {
        return given;
    }
    // Kept for every instance, so read as none of them.
    let _outside = super::enclosing_models::Among::none();
    let mut out: HashMap<String, Given> = HashMap::new();
    let mut held: Vec<(&Constrained, &str, &str)> = registry
        .values()
        .filter_map(|old| {
            let (owner, short) = old.name.rsplit_once('.')?;
            Some((&**old.constraint.as_ref()?, owner, short))
        })
        .collect();
    // The nearest package first, since what it writes outranks what a
    // package it extends does. The registry has no order of its own.
    held.sort_by_key(|(_, owner, short)| (*short, *owner));
    let above = |owner: &str| {
        held.iter()
            .filter(|(_, other, _)| super::inlining::descends_from(registry, owner, other))
            .count()
    };
    let mut ranked: Vec<_> = held.iter().map(|one| (above(one.1), *one)).collect();
    ranked.sort_by_key(|(above, _)| std::cmp::Reverse(*above));
    for (_, (constraint, owner, short)) in ranked {
        let asked = lookup(registry, &constraint.class, owner, &[]);
        for package in registry.values().filter(|p| p.kind == ClassKind::Package) {
            let Some(new) = registry.get(format!("{}.{short}", package.name).as_str()) else {
                continue;
            };
            if package.name == owner
                || !super::inlining::descends_from(registry, &package.name, owner)
            {
                continue;
            }
            let judged = match asked {
                Some(asked) => super::inheritance::meets_constraint(
                    registry,
                    &new.name,
                    &asked.name,
                    short,
                    &[],
                ),
                None => Err(format!(
                    "unknown constraining class `{}` of `{short}`",
                    constraint.class
                )),
            };
            let given = out
                .entry(new.name.clone())
                .or_insert_with(|| Ok(Vec::new()));
            if let (true, Err(why)) = (given.is_ok(), judged) {
                *given = Err(why);
            }
            if let Ok(so_far) = given {
                for (name, value) in &constraint.modifiers {
                    if !so_far.iter().any(|(known, _)| known == name) {
                        let value = substitute_class_constants(value, registry, owner, &[], &[]);
                        so_far.push((name.clone(), value));
                    }
                }
            }
        }
    }
    let given = known(&out);
    CONSTRAINED.with(|held| *held.borrow_mut() = Some(out));
    given
}

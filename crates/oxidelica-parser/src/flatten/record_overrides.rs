//! What an `extends` or a short package writes on a field of a record
//! constant it inherits.
//!
//! `package B extends A(c(x = 1))` changes one field of the record `c` of
//! `A` and leaves the others as `A` wrote them (7.2). The gathering of a
//! package's constants took only the modifiers naming a whole constant,
//! so the field kept the value of the base, without a word.

use super::lookup::lookup;
use super::operators::record_fields_of;
use super::MAX_DEPTH;
use crate::ast::{ClassDef, ClassKind, Expr};
use std::collections::HashMap;
use std::sync::Arc;

/// Whether what is written on the record constants of a base is left
/// unread, as it was: `OXIDELICA_RECORD_OVERRIDES_UNREAD=1`, so that one
/// binary gives both halves of a measurement.
pub(super) fn unread() -> bool {
    static UNREAD: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *UNREAD.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_OVERRIDES_UNREAD").is_some())
}

/// Whether a modifier further out than its declaration is written on the
/// constant `name` of `owner`, on the whole of it or on a field.
///
/// Where one is, the modifiers of the declaration are not the last word,
/// and the value is read off the gathering, which has laid the one over
/// the other.
pub(super) fn written_over(
    registry: &HashMap<&str, &ClassDef>,
    owner: &ClassDef,
    name: &str,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH || unread() {
        return false;
    }
    let names_it = |written: &[(String, Expr)]| {
        written.iter().any(|(path, _)| {
            path.strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        })
    };
    if depth == 0
        && super::statements::alias_modifiers(&owner.name).is_some_and(|held| names_it(&held))
    {
        return true;
    }
    if owner.components.iter().any(|c| c.name == name) {
        return false;
    }
    owner.extends.iter().any(|extend| {
        names_it(&extend.modifiers)
            || lookup(registry, &extend.base, &owner.name, &owner.imports)
                .filter(|base| base.name != owner.name)
                .is_some_and(|base| written_over(registry, base, name, depth + 1))
    })
}

/// Lay a modifier of a field, `c.x`, over the gathered constants of the
/// package `of`, which holds the record `c`.
pub(super) fn lay_over(
    registry: &HashMap<&str, &ClassDef>,
    of: &ClassDef,
    path: &str,
    value: Expr,
    out: &mut [(String, Option<Expr>)],
) {
    if unread() {
        return;
    }
    let Some((name, field)) = path.split_once('.') else {
        return;
    };
    let Some(held) = out.iter_mut().find(|(known, _)| known == name) else {
        return;
    };
    let Some(record) = record_of(registry, of, name, 0) else {
        return;
    };
    if let Some(laid) = with_field(registry, record, held.1.as_ref(), field, value, 0) {
        held.1 = Some(laid);
    }
}

/// The record a component of a class was declared from, the class's own
/// or an inherited one.
fn record_of<'a>(
    registry: &HashMap<&'a str, &'a ClassDef>,
    of: &ClassDef,
    name: &str,
    depth: usize,
) -> Option<&'a ClassDef> {
    if depth > MAX_DEPTH {
        return None;
    }
    if let Some(held) = of.components.iter().find(|c| c.name == name) {
        return lookup(registry, &held.type_name, &of.name, &of.imports)
            .filter(|found| found.kind == ClassKind::Record);
    }
    of.extends.iter().find_map(|extend| {
        let base = lookup(registry, &extend.base, &of.name, &of.imports)
            .filter(|base| base.name != of.name)?;
        record_of(registry, base, name, depth + 1)
    })
}

/// Whether what a record declares on a record inside it is forgotten
/// where one field of that is written:
/// `OXIDELICA_RECORD_PARTS_FORGET=1`, the old reading.
pub(super) fn parts_forget() -> bool {
    static FORGET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FORGET.get_or_init(|| std::env::var_os("OXIDELICA_RECORD_PARTS_FORGET").is_some())
}

/// What a record declares for a record inside it, `C i(x = 3, w = 9)`:
/// `u(i(x = 5))` writes over the `x` and leaves the `w`.
fn declared_part(
    registry: &HashMap<&str, &ClassDef>,
    record: &ClassDef,
    field: &str,
    given: &[Expr],
) -> Option<Expr> {
    if parts_forget() {
        return None;
    }
    let members = super::record_fields::record_components(registry, record, 0);
    let member = members.iter().find(|member| member.name == field)?;
    let declared = member
        .binding
        .clone()
        .or_else(|| super::constants::written_by_modifiers(registry, record, member))?;
    let given = given
        .iter()
        .filter_map(|arg| match arg {
            Expr::NamedArg(name, value) => Some((name.clone(), value.as_ref().clone())),
            _ => None,
        })
        .collect();
    Some(super::arrays::in_the_records_terms(
        &declared, record, &members, registry, &given,
    ))
}

/// The constructor a record's value comes to with one field given anew.
pub(super) fn with_field(
    registry: &HashMap<&str, &ClassDef>,
    record: &ClassDef,
    held: Option<&Expr>,
    path: &str,
    value: Expr,
    depth: usize,
) -> Option<Expr> {
    if depth > MAX_DEPTH {
        return None;
    }
    let (field, deeper) = match path.split_once('.') {
        Some((field, deeper)) => (field, Some(deeper)),
        None => (path, None),
    };
    let named = |name: &str, value: Expr| Expr::NamedArg(name.to_string(), Arc::new(value));
    let fields = record_fields_of(registry, record, 0);
    if !fields.iter().any(|known| known == field) {
        return None;
    }
    let mut given: Vec<Expr> = match held {
        None => Vec::new(),
        // An array of records: the field of every element.
        Some(Expr::Array(items)) => {
            let laid: Option<Vec<Expr>> = items
                .iter()
                .enumerate()
                .map(|(at, item)| {
                    let one = match &value {
                        Expr::Array(each) if each.len() == items.len() => each[at].clone(),
                        whole => whole.clone(),
                    };
                    with_field(registry, record, Some(item), path, one, depth + 1)
                })
                .collect();
            return laid.map(Expr::Array);
        }
        // `c = other`: the fields left alone are those of the other.
        Some(Expr::Ref(other)) => fields
            .iter()
            .map(|name| named(name, Expr::Ref(format!("{other}.{name}"))))
            .collect(),
        Some(Expr::Call(called, args)) => {
            lookup(registry, called, &record.name, &record.imports)
                .filter(|found| found.kind == ClassKind::Record)?;
            args.iter()
                .enumerate()
                .map(|(at, arg)| match arg {
                    Expr::NamedArg(..) => Some(arg.clone()),
                    by_place => fields.get(at).map(|name| named(name, by_place.clone())),
                })
                .collect::<Option<Vec<Expr>>>()?
        }
        Some(_) => return None,
    };
    let before = given
        .iter()
        .position(|arg| matches!(arg, Expr::NamedArg(name, _) if name == field));
    let value = match deeper {
        None => value,
        Some(deeper) => {
            let inner = record_of(registry, record, field, 0)?;
            let held = before.and_then(|at| match &given[at] {
                Expr::NamedArg(_, value) => Some(value.as_ref().clone()),
                _ => None,
            });
            let held = held.or_else(|| declared_part(registry, record, field, &given));
            with_field(registry, inner, held.as_ref(), deeper, value, depth + 1)?
        }
    };
    match before {
        Some(at) => given[at] = named(field, value),
        None => given.push(named(field, value)),
    }
    Some(Expr::Call(record.name.clone(), given))
}

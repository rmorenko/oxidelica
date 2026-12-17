//! Sorting the equations of a flat model: which of them states a
//! derivative, which are algebraic, and which derivatives no equation
//! named at all.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the three names the planning stages still read.

use crate::*;

/// The equations of a model, sorted: what each state's derivative is,
/// and everything else.
///
/// The third part names the derivatives no equation stated on its own:
/// each is carried as an algebraic unknown of its own.
type SortedEquations = (HashMap<String, Expr>, Vec<(Expr, Expr)>, Vec<String>);

/// Whether a second definition of a derivative by a bare name is read
/// as an alias of the first. `OXIDELICA_NO_DER_ALIAS` keeps the old
/// reading, which refused it as two equations for one derivative, so
/// one binary can be measured against itself.
fn der_alias_open() -> bool {
    !crate::walk::switch_set("OXIDELICA_NO_DER_ALIAS")
}

/// The name an unstated derivative is carried under.
///
/// It is spelled the way the model writes it, which no identifier can
/// be, so nothing a model declares can collide with it. Index
/// reduction already names a demoted state's derivative this way, so a
/// derivative is read by one name wherever it came from.
pub(crate) fn derivative_name(state: &str) -> String {
    format!("der({state})")
}

/// Replace every `der(x)` with the unknown standing for it.
fn name_derivatives(expr: &Expr, seen: &mut Vec<String>) -> Expr {
    if let Some(state) = expr.as_der_of() {
        let name = derivative_name(state);
        if !seen.iter().any(|s| s == state) {
            seen.push(state.to_string());
        }
        return Expr::Ref(name);
    }
    match expr {
        Expr::Call(name, args) => {
            let mut out = Vec::with_capacity(args.len());
            for arg in args {
                out.push(name_derivatives(arg, seen));
            }
            Expr::Call(name.clone(), out)
        }
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(name_derivatives(inner, seen))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(name_derivatives(inner, seen))),
        Expr::Bin(op, l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Bin(
                *op,
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::Rel(op, l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Rel(
                *op,
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::And(l, r) => {
            let left = name_derivatives(l, seen);
            Expr::And(
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::Or(l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Or(
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::If(c, a, b) => {
            let condition = name_derivatives(c, seen);
            let then = name_derivatives(a, seen);
            Expr::If(
                std::sync::Arc::new(condition),
                std::sync::Arc::new(then),
                std::sync::Arc::new(name_derivatives(b, seen)),
            )
        }
        other => other.clone(),
    }
}

/// Sort the equations into the ones that give a state its derivative
/// and the ones that are algebraic.
///
/// `der(x)` standing alone on one side is what makes the first kind
/// recognisable, and an equation stating one in place - `i = C *
/// der(v)` - is rearranged into that form. What is left over holds a
/// derivative nothing states on its own: `der(x) + der(y) = 1` says
/// something about two of them at once, and no rearrangement gives
/// either. Those are carried as algebraic unknowns, one per
/// derivative, and the equations that hold them stay as they are -
/// the matching, the tearing and the solver then treat a derivative
/// like any other unknown, which is what a DAE is.
pub(in crate::compile) fn split_equations(
    equations: &[EquationItem],
    continuous: &[&str],
) -> Result<SortedEquations, SimError> {
    let mut state_rhs: HashMap<String, Expr> = HashMap::new();
    let mut algebraic_eqs: Vec<(Expr, Expr)> = Vec::new();

    for EquationItem { lhs, rhs, .. } in equations {
        // der(v) = expr  |  expr = der(v)
        let (target, value) = if let Some(v) = lhs.as_der_of() {
            (Some(v), rhs)
        } else if let Some(v) = rhs.as_der_of() {
            (Some(v), lhs)
        } else {
            (None, rhs)
        };
        // `der(x) = der(y)` states neither on its own: it is a
        // relation between two derivatives, and belongs with the
        // equations that are solved rather than stepped with.
        if let Some(state) = target.filter(|_| !value.contains_der()) {
            if !continuous.contains(&state) {
                return err(format!(
                    "der({state}): {state} is not a continuous variable"
                ));
            }
            // A second definition is an alias when either of the two is
            // a bare name: the gear's `a_rel = der(spring.w_rel)` beside
            // the spring's own `a_rel = der(w_rel)`. The definition that
            // is an expression stays the one a solver steps with, and the
            // bare one is an equation of the algebraic side saying what
            // that name is worth. The order they were met in does not
            // decide it.
            if let Some(first) = state_rhs.get(state).cloned() {
                if der_alias_open() {
                    if matches!(value, Expr::Ref(_)) {
                        algebraic_eqs.push((lhs.clone(), rhs.clone()));
                        continue;
                    }
                    if matches!(first, Expr::Ref(_)) {
                        let der = Expr::Call("der".into(), vec![Expr::Ref(state.to_string())]);
                        algebraic_eqs.push((der, first));
                        state_rhs.insert(state.to_string(), value.clone());
                        continue;
                    }
                }
                return err(format!("two equations for der({state})"));
            }
            state_rhs.insert(state.to_string(), value.clone());
            continue;
        }
        algebraic_eqs.push((lhs.clone(), rhs.clone()));
    }

    // What is left may still hold a derivative. Where an equation is
    // the only thing saying what one comes to - `i = C * der(v)`, which
    // is how a library states the relation - it is rearranged into the
    // form a solver steps with. An equation that merely *uses* a
    // derivative another equation already defines is not touched:
    // `y = der(x) + 1` alongside `der(x) = 1` says what `y` is, and
    // reading it the other way would claim a second definition of
    // `der(x)`. Equations are taken in the order they were written, so
    // which one defines a derivative is settled and repeatable.
    //
    // Not where the rearrangement divides by a name whose own equation
    // folds to zero on every branch: `i = c*der(x)` beside `c = if x <
    // 0.5 then 0 else 0` says nothing about `der(x)`, and `der(x) =
    // i/c` is an infinity handed to the solver as though it were a
    // value. Left as it is, the equation reaches the layer that can
    // say the derivative is undetermined.
    let zero_names: std::collections::HashSet<String> =
        if crate::walk::switch_set("OXIDELICA_NO_FLAT_IF") {
            std::collections::HashSet::new()
        } else {
            algebraic_eqs
                .iter()
                .filter_map(|(l, r)| match (l, r) {
                    (Expr::Ref(name), Expr::If(_, a, b))
                        if matches!(
                            (a.as_ref(), b.as_ref()),
                            (Expr::Number(x), Expr::Number(y)) if *x == 0.0 && *y == 0.0
                        ) =>
                    {
                        Some(name.clone())
                    }
                    _ => None,
                })
                .collect()
        };
    let divides_by_zero = |value: &Expr| -> bool {
        fn walk(e: &Expr, zeros: &std::collections::HashSet<String>) -> bool {
            if let Expr::Bin(BinOp::Div, _, d) = e {
                if matches!(d.as_ref(), Expr::Ref(n) if zeros.contains(n)) {
                    return true;
                }
            }
            let mut hit = false;
            e.map_children(&mut |c| {
                hit |= walk(c, zeros);
                c.clone()
            });
            hit
        }
        !zero_names.is_empty() && walk(value, &zero_names)
    };
    let mut left_over = Vec::new();
    for (lhs, rhs) in std::mem::take(&mut algebraic_eqs) {
        let taken = isolate_der(&lhs, &rhs).filter(|(state, value)| {
            !state_rhs.contains_key(state)
                && !value.contains_der()
                && !divides_by_zero(value)
                && (unknown_divisor_off() || !divides_by_unknown(value, continuous))
        });
        match taken {
            Some((state, value)) => {
                if !continuous.contains(&state.as_str()) {
                    return err(format!(
                        "der({state}): {state} is not a continuous variable"
                    ));
                }
                state_rhs.insert(state, value);
            }
            None => left_over.push((lhs, rhs)),
        }
    }
    for (lhs, rhs) in left_over {
        algebraic_eqs.push((lhs, rhs));
    }

    // What still holds a derivative gives it a name and keeps the
    // equation. The state stays a state - the run integrates it - and
    // its right-hand side is the unknown the algebraic layer solves
    // for.
    let mut implicit: Vec<String> = Vec::new();
    // A derivative another equation already states, and this one only
    // reads: `y = der(x) + 1` beside `der(x) = 3`. It is named the same
    // way, and what it is worth is said by an equation of its own, so
    // the balance is kept and nothing is defined twice.
    let mut read_only: Vec<String> = Vec::new();
    for (lhs, rhs) in &mut algebraic_eqs {
        if !lhs.contains_der() && !rhs.contains_der() {
            continue;
        }
        let mut seen = Vec::new();
        *lhs = name_derivatives(lhs, &mut seen);
        *rhs = name_derivatives(rhs, &mut seen);
        for state in seen {
            if !continuous.contains(&state.as_str()) {
                return err(format!(
                    "der({state}): {state} is not a continuous variable"
                ));
            }
            if state_rhs.contains_key(&state) {
                if !read_only.iter().any(|s| s == &state) {
                    read_only.push(state);
                }
                continue;
            }
            if !implicit.iter().any(|s| s == &state) {
                implicit.push(state);
            }
        }
    }
    for state in &implicit {
        state_rhs.insert(state.clone(), Expr::Ref(derivative_name(state)));
    }
    for state in &read_only {
        let value = state_rhs
            .get(state)
            .expect("a derivative another equation stated")
            .clone();
        algebraic_eqs.push((Expr::Ref(derivative_name(state)), value));
    }
    implicit.extend(read_only);
    Ok((state_rhs, algebraic_eqs, implicit))
}

/// Whether a derivative may still be got out of an equation by dividing
/// by an unknown, as it was before. `OXIDELICA_UNKNOWN_DIVISOR` keeps the
/// old reading, so that one binary gives both numbers.
fn unknown_divisor_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_UNKNOWN_DIVISOR").is_some())
}

/// Whether a value divides by a name of the continuous system. Getting
/// `der(phi)` out of `p = tau * der(phi)` as `p / tau` is only the same
/// equation where `tau` is not zero, and an unknown may start at zero:
/// the power sensor of `IMC_withLosses` does exactly that. Such an
/// equation is left as it stands, for the implicit side to solve.
fn divides_by_unknown(e: &Expr, continuous: &[&str]) -> bool {
    if let Expr::Bin(BinOp::Div, _, d) = e {
        let mut hit = false;
        fn names(e: &Expr, continuous: &[&str], hit: &mut bool) {
            if let Expr::Ref(n) = e {
                *hit |= continuous.contains(&n.as_str());
            }
            e.map_children(&mut |c| {
                names(c, continuous, hit);
                c.clone()
            });
        }
        names(d, continuous, &mut hit);
        if hit {
            return true;
        }
    }
    let mut hit = false;
    e.map_children(&mut |c| {
        hit |= divides_by_unknown(c, continuous);
        c.clone()
    });
    hit
}

/// Get the derivative out of an equation that states it in place:
/// `i = C * der(v)` is the same equation as `der(v) = i / C`, and the
/// second is the one an explicit solver can step with.
///
/// The derivative has to occur once, on one side and nowhere on the
/// other. Then the operations between it and the top of that side are
/// undone one at a time, each moving to the other side as its
/// opposite. Only the ones that can be undone without a case analysis
/// are tried: sums, differences, products, quotients and negation.
/// Anything else - a derivative under a power, inside a call, or on
/// both sides - is left alone and refused where it was.
fn isolate_der(lhs: &Expr, rhs: &Expr) -> Option<(String, Expr)> {
    let (mut held, mut other) = match (lhs.contains_der(), rhs.contains_der()) {
        (true, false) => (lhs.clone(), rhs.clone()),
        (false, true) => (rhs.clone(), lhs.clone()),
        _ => return None,
    };
    for _ in 0..MAX_ISOLATION {
        if let Some(state) = held.as_der_of() {
            return Some((state.to_string(), other));
        }
        let (next, moved) = match held {
            // `-a = other` is `a = -other`.
            Expr::Neg(inner) => (
                std::sync::Arc::unwrap_or_clone(inner),
                Expr::Neg(std::sync::Arc::new(other)),
            ),
            Expr::Bin(op, a, b) => {
                let left = a.contains_der();
                // The side without the derivative is what moves, so
                // exactly one of them may hold it.
                if left == b.contains_der() {
                    return None;
                }
                match (op, left) {
                    // a + b = other  ->  a = other - b
                    (BinOp::Add, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Sub, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Add, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Sub, std::sync::Arc::new(other), a),
                    ),
                    // a - b = other  ->  a = other + b  |  b = a - other
                    (BinOp::Sub, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Add, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Sub, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Sub, a, std::sync::Arc::new(other)),
                    ),
                    // a * b = other  ->  a = other / b
                    (BinOp::Mul, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Div, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Mul, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Div, std::sync::Arc::new(other), a),
                    ),
                    // a / b = other  ->  a = other * b  |  b = a / other
                    (BinOp::Div, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Mul, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Div, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Div, a, std::sync::Arc::new(other)),
                    ),
                    // A derivative under a power would need a root,
                    // and which root depends on the exponent.
                    (BinOp::Pow, _) => return None,
                }
            }
            _ => return None,
        };
        held = next;
        other = moved;
    }
    None
}

/// How many operations deep a derivative may sit and still be got out.
/// A physical relation states it within a few; a longer chain is a
/// sign that this is not the shape being looked for.
const MAX_ISOLATION: usize = 8;

/// The states, and the algebraic unknowns left over.
pub(in crate::compile) fn unknowns_of(
    continuous: &[&str],
    state_rhs: &HashMap<String, Expr>,
    implicit: &[String],
) -> (Vec<String>, Vec<String>) {
    let states = continuous
        .iter()
        .filter(|n| state_rhs.contains_key(**n))
        .map(|n| n.to_string())
        .collect();
    let mut unknowns: Vec<String> = continuous
        .iter()
        .filter(|n| !state_rhs.contains_key(**n))
        .map(|n| n.to_string())
        .collect();
    // A derivative no equation stated on its own is solved for beside
    // them, which is what keeps the equation holding it matched.
    unknowns.extend(implicit.iter().map(|state| derivative_name(state)));
    (states, unknowns)
}

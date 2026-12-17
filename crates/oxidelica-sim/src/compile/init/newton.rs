//! What a Newton solve of an initialisation settled on, and the two
//! readings of the model it needs: the parameters that stand on a name
//! the initialisation finds, and an expression written out as text for
//! the refusal that names it.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the five names the initialisation reads.

use crate::*;

/// What a Newton solve of an initialisation settled on: the point, and
/// the residual of every condition there with its row of the Jacobian,
/// a condition left out of the solve included.
pub(in crate::compile) struct NewtonAnswer {
    pub(in crate::compile) y: Vec<f64>,
    pub(in crate::compile) residual: Vec<f64>,
    pub(in crate::compile) jacobian: Vec<Vec<f64>>,
}

/// The model with every parameter that stands on one the
/// initialisation finds written out as its binding, or `None` where no
/// parameter does. Bindings are followed through each other, so a
/// chain `k = c2; c2 = c` reads `c` at its end.
pub(in crate::compile) fn dependents_of_found(model: &Model, found: &[String]) -> Option<Model> {
    if found.is_empty() {
        return None;
    }
    let bindings: HashMap<&str, &Expr> = model
        .components
        .iter()
        .filter(|c| c.variability == Variability::Parameter)
        .filter_map(|c| c.binding.as_ref().map(|b| (c.name.as_str(), b)))
        .collect();
    // Which bound parameters reach a found one, worked as a fixpoint
    // over the bindings rather than by recursion, so a cycle ends.
    let mut reaching: Vec<&str> = found.iter().map(String::as_str).collect();
    loop {
        let before = reaching.len();
        for (name, binding) in &bindings {
            if reaching.contains(name) {
                continue;
            }
            let mut refs = Vec::new();
            binding.collect_refs(&mut refs);
            if refs.iter().any(|r| reaching.contains(r)) {
                reaching.push(name);
            }
        }
        if reaching.len() == before {
            break;
        }
    }
    let dependents: HashMap<&str, &Expr> = bindings
        .into_iter()
        .filter(|(name, _)| reaching.contains(name) && !found.iter().any(|f| f == name))
        .collect();
    if dependents.is_empty() {
        return None;
    }
    fn written_out(expr: &Expr, dependents: &HashMap<&str, &Expr>, depth: usize) -> Expr {
        match expr {
            Expr::Ref(name) if depth < 16 => match dependents.get(name.as_str()) {
                Some(binding) => written_out(binding, dependents, depth + 1),
                None => expr.clone(),
            },
            _ => expr.map_children(&mut |child| written_out(child, dependents, depth)),
        }
    }
    let fix = |e: &mut Expr| *e = written_out(e, &dependents, 0);
    let mut out = model.clone();
    for equation in out
        .equations
        .iter_mut()
        .chain(out.initial_equations.iter_mut())
    {
        fix(&mut equation.lhs);
        fix(&mut equation.rhs);
    }
    for conditional in &mut out.conditional {
        conditional.conditions.iter_mut().for_each(fix);
        for equation in conditional.branches.iter_mut().flatten() {
            fix(&mut equation.lhs);
            fix(&mut equation.rhs);
        }
    }
    Some(out)
}

/// Whether a demoted condition the matching paired with nothing may
/// stand for a parameter left to the initialisation.
/// `OXIDELICA_NO_PARAMETER_CONDITIONS` drops it as before.
pub(in crate::compile) fn parameter_conditions_open() -> bool {
    std::env::var_os("OXIDELICA_NO_PARAMETER_CONDITIONS").is_none()
}

/// Whether a section two or more over may leave out the conditions the
/// matching paired with nothing. `OXIDELICA_NO_SURPLUS_INIT` refuses as
/// before.
pub(in crate::compile) fn surplus_init_open() -> bool {
    std::env::var_os("OXIDELICA_NO_SURPLUS_INIT").is_none()
}

/// Whether `OXIDELICA_NO_REDUNDANT_INIT` keeps the old refusal of a
/// section one condition over. Read by its value: `1` refuses as
/// before, anything else leaves the leaving out on.
pub(in crate::compile) fn redundant_init_off() -> bool {
    std::env::var("OXIDELICA_NO_REDUNDANT_INIT").is_ok_and(|said| said == "1")
}

/// An expression as source text, for a refusal that names a written
/// equation. What it cannot spell it shows as the tree, which is
/// longer but still the expression rather than a guess at it.
pub(crate) fn expression_text(expr: &Expr) -> String {
    match expr {
        Expr::Number(value) => format!("{value}"),
        Expr::Ref(name) => name.clone(),
        Expr::Time => "time".to_string(),
        Expr::Neg(inner) => format!("-{}", expression_text(inner)),
        Expr::Bin(op, left, right) => format!(
            "({} {} {})",
            expression_text(left),
            op.text(),
            expression_text(right)
        ),
        Expr::Call(name, args) => format!(
            "{name}({})",
            args.iter()
                .map(expression_text)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => format!("{other:?}"),
    }
}

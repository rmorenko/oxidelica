//! Folding away what a zero parameter makes nothing: the terms, the
//! divisions, the variables a model set to zero throughout, and the
//! switches that let each of those be turned off for a pair.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the nine names the rest of the planning reads.

use crate::compile::names::names_once;
use crate::*;

/// Whether a derivative multiplied by a zero parameter is quenched.
///
/// On by default; `OXIDELICA_NO_ZERO_DER=1` keeps the old division.
pub(in crate::compile) fn quench_zero_derivatives() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_DER").is_none()
}

/// Whether a zero parameter quenches whatever it multiplies, or only a
/// derivative. `OXIDELICA_ZERO_DER_ONLY=1` gives the old reach.
fn quench_zero_terms() -> bool {
    std::env::var_os("OXIDELICA_ZERO_DER_ONLY").is_none()
}

/// Whether a zero element of an array parameter quenches a term like a
/// zero scalar does. `OXIDELICA_QUENCH_ELEMENTS=1` lets it, which is
/// the reach that cost `GearConstraint`.
pub(in crate::compile) fn spare_no_elements() -> bool {
    std::env::var_os("OXIDELICA_QUENCH_ELEMENTS").is_some()
}

/// Whether a zero numerator quenches a quotient. On by default;
/// `OXIDELICA_NO_ZERO_DIV=1` stops the walk at the division, as before.
fn quench_through_division() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_DIV").is_none()
}

/// Whether a variable an equation sets to zero for the whole run
/// quenches a derivative it scales. On by default;
/// `OXIDELICA_NO_ZERO_VAR=1` reads only parameters, as before.
pub(in crate::compile) fn quench_zero_variables() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_VAR").is_none()
}

/// Whether a conditional with zero on both branches is zero throughout.
/// On by default, and with it the division's denominator is judged by
/// the whole walk, so `x / (z * 2)` with `z` zero is not called zero.
/// `OXIDELICA_NO_ZERO_IF=1` brings back the old reading of both.
fn quench_zero_if() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_IF").is_none()
}

/// A conditional whose guard is a settled value is read by the branch
/// it names when asked whether it is zero: `if init then -1e40 else
/// C*(1 + v^2)` with `init = false` and `C = 0` is zero for the whole
/// run, though one branch is not. `OXIDELICA_NO_FOLD_GUARD=1` brings
/// back the reading that asks both branches.
fn fold_guard_on() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_GUARD").is_none()
}

/// Whether a guard written over parameters alone, not only a bare
/// parameter, picks its branch. `OXIDELICA_NO_FOLD_GUARD_WHOLE=1`
/// keeps the bare reading, for the other half of a pair.
fn fold_guard_whole_on() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_GUARD_WHOLE").is_none()
}

/// The value of a guard every name of which is a parameter, or `None`
/// where it names anything that can move or does not fold.
fn guard_of_parameters(cond: &Expr, params: &crate::compile::FxMap<String, f64>) -> Option<bool> {
    use oxidelica_parser::RelOp;
    let mut refs = Vec::new();
    cond.collect_refs(&mut refs);
    if !all_are_parameters(&refs, params) {
        return None;
    }
    // The table is built once per guard from the guard's own names,
    // not once per leaf from every parameter of the model: a model
    // carries thousands of parameters and a guard names two.
    let table: HashMap<&str, f64> = refs.iter().map(|r| (*r, params[*r])).collect();
    fn number(e: &Expr, table: &HashMap<&str, f64>) -> Option<f64> {
        match crate::symbolic::simplify(&crate::symbolic::substitute_all(e, table)) {
            Expr::Number(n) if n.is_finite() => Some(n),
            _ => None,
        }
    }
    fn truth(c: &Expr, table: &HashMap<&str, f64>) -> Option<bool> {
        match c {
            Expr::Bool(b) => Some(*b),
            Expr::Ref(_) | Expr::Number(_) => number(c, table).map(|n| n != 0.0),
            Expr::Not(inner) => truth(inner, table).map(|b| !b),
            Expr::And(l, r) => Some(truth(l, table)? && truth(r, table)?),
            Expr::Or(l, r) => Some(truth(l, table)? || truth(r, table)?),
            Expr::Rel(op, l, r) => {
                let (a, b) = (number(l, table)?, number(r, table)?);
                Some(match op {
                    RelOp::Lt => a < b,
                    RelOp::Le => a <= b,
                    RelOp::Gt => a > b,
                    RelOp::Ge => a >= b,
                    RelOp::Eq => a == b,
                    RelOp::Ne => a != b,
                })
            }
            _ => None,
        }
    }
    truth(cond, &table)
}

/// A denominator that cannot be read as a zero: anything but a
/// parameter worth zero or a literal zero. `0/0` is not zero, it is no
/// number at all, and the quench must not answer it with one.
fn not_a_known_zero(expr: &Expr, params: &crate::compile::FxMap<String, f64>) -> bool {
    !zero_parameter(expr, params)
}

/// Is this expression a parameter, or a product of them, worth exactly
/// zero? Only a parameter counts: a variable that happens to be zero
/// now is not zero over the step.
///
/// A quotient counts when its numerator does and its denominator is
/// not itself a known zero. `Taur * Is / vt` parses as `(Taur * Is) /
/// vt`, a division at the top, and the walk stopped one node short of
/// the zero it was looking for: a transistor whose transit time the
/// card leaves at zero kept `0 * der(vbc)` and the solved form divided
/// by it. A denominator that is a variable may in principle reach
/// zero, but there the model's own term is no number either, so
/// quenching it answers nothing the model would have answered.
fn zero_parameter(expr: &Expr, params: &crate::compile::FxMap<String, f64>) -> bool {
    match expr {
        Expr::Number(n) => *n == 0.0,
        Expr::Ref(name) => params.get(name.as_str()) == Some(&0.0),
        Expr::Neg(inner) => zero_parameter(inner, params),
        Expr::Bin(BinOp::Mul, a, b) => zero_parameter(a, params) || zero_parameter(b, params),
        Expr::Bin(BinOp::Div, a, b) => {
            quench_through_division() && zero_parameter(a, params) && not_a_known_zero(b, params)
        }
        _ => false,
    }
}

/// Is this expression zero for the whole run, given the variables
/// already known to be? A sum counts when every term does, which is
/// what `cbc = 0 + Capcjc` with `Capcjc = 0` is once the parameter
/// terms have been quenched.
fn zero_throughout(
    expr: &Expr,
    params: &crate::compile::FxMap<String, f64>,
    zeros: &std::collections::HashSet<String>,
) -> bool {
    zero_throughout_with(expr, params, zeros, quench_zero_if())
}

/// `zero_throughout` with the conditional rule given rather than read
/// from the environment, so a test can ask both halves at once.
fn zero_throughout_with(
    expr: &Expr,
    params: &crate::compile::FxMap<String, f64>,
    zeros: &std::collections::HashSet<String>,
    zero_if: bool,
) -> bool {
    let z = |e: &Expr| zero_throughout_with(e, params, zeros, zero_if);
    match expr {
        Expr::Ref(name) if zeros.contains(name.as_str()) => true,
        Expr::Neg(inner) => z(inner),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => z(a) && z(b),
        Expr::Bin(BinOp::Mul, a, b) => z(a) || z(b),
        Expr::Bin(BinOp::Div, a, b) => {
            z(a) && if zero_if {
                // With the rule the denominator is judged by the
                // whole walk, so a zero that only a conditional or a
                // product of zeros carries cannot pass for a divisor:
                // `0/0` is no number at all.
                !z(b)
            } else {
                not_a_known_zero(b, params)
                    && !matches!(&**b, Expr::Ref(name) if zeros.contains(name.as_str()))
            }
        }
        // Both branches zero: zero whichever branch holds. The
        // condition is never read, so no branch is chosen on a value
        // that may move.
        // A guard the run cannot move picks its branch outright.
        Expr::If(cond, then, other)
            if zero_if
                && fold_guard_on()
                && matches!(&**cond, Expr::Ref(n) if params.contains_key(n.as_str())) =>
        {
            let Expr::Ref(n) = &**cond else {
                unreachable!()
            };
            if params[n.as_str()] == 0.0 {
                z(other)
            } else {
                z(then)
            }
        }
        // And a guard written over parameters alone - `not (capIsGiven
        // > 0.5)` - is as unmovable as one that names a parameter bare.
        // Asked once: a guard that does not fold falls back to both
        // branches below rather than being judged twice.
        Expr::If(cond, then, other) if zero_if => {
            let picked = if fold_guard_on() && fold_guard_whole_on() {
                guard_of_parameters(cond, params)
            } else {
                None
            };
            match picked {
                Some(true) => z(then),
                Some(false) => z(other),
                None => z(then) && z(other),
            }
        }
        // A `smooth` kept for the event search holds the value it wraps.
        Expr::Call(name, args)
            if oxidelica_parser::operator_name(name) == "smooth" && args.len() == 2 =>
        {
            z(&args[1])
        }
        _ => zero_parameter(expr, params),
    }
}

/// The variables an equation holds at zero for the whole run: `v = e`
/// where `e` is zero throughout, taken to a fixpoint so a zero can
/// travel through a chain of definitions. An equation holds at every
/// instant whichever unknown the matching later gives it to, so the
/// variable is zero over the run and not only at the point it was read
/// - which is what lets it quench like a parameter.
pub(in crate::compile) fn zero_variables(
    equations: &[EquationItem],
    params: &crate::compile::FxMap<String, f64>,
) -> std::collections::HashSet<String> {
    let mut zeros = std::collections::HashSet::new();
    loop {
        let before = zeros.len();
        for item in equations {
            for (side, other) in [(&item.lhs, &item.rhs), (&item.rhs, &item.lhs)] {
                if let Expr::Ref(name) = side {
                    if !params.contains_key(name.as_str())
                        && !zeros.contains(name.as_str())
                        && zero_throughout(other, params, &zeros)
                    {
                        zeros.insert(name.clone());
                    }
                }
            }
        }
        if zeros.len() == before {
            return zeros;
        }
    }
}

/// Whether a variable held at zero quenches whatever it multiplies, or
/// only a derivative. Set, `OXIDELICA_ZERO_VAR_DER_ONLY` gives the old
/// reach - a derivative only - for the other half of a measurement
/// from one binary; its value is not read, only whether it is there.
pub(in crate::compile) fn quench_zero_variable_terms() -> bool {
    !crate::walk::switch_set("OXIDELICA_ZERO_VAR_DER_ONLY")
}

/// Replace `v * y` by zero where `v` is a variable held at zero for the
/// whole run. The equation that sets `v` still stands, and `v` is zero
/// at every instant whichever unknown the matching gives it to, so the
/// product is zero over the run and not only where it was read - the
/// same reason a parameter at zero quenches the unknown it scales.
///
/// It was first done for a derivative only, on the grounds that a
/// variable is no structural symbol the way a parameter's name is. That
/// left the product standing in the structure while saying nothing
/// about its other factor: the rolling wheel's frame rotation is the
/// identity by `nullRotation()`, written as equations, so `R.T[1,3] *
/// a` names the joint's acceleration in a row whose value never reads
/// it, and the matching built a block on it whose Jacobian has a row
/// of zeros. `DoublePendulum` stood behind the same shape.
///
/// Beyond a derivative, the zero has to be carried by a variable and
/// not by a literal written into the product: `zero_throughout` reads
/// `x * 0.0` as zero too, and the quasi-static machines write exactly
/// that for the real part of `j*omega*L`. The parameter rule leaves such
/// a literal standing on purpose (`named_zero`), and taking it here cost
/// `IMC_Transformer` twenty-five Jacobians it did not need.
pub(in crate::compile) fn quench_zero_var(
    expr: &Expr,
    zeros: &std::collections::HashSet<String>,
    any: bool,
) -> Expr {
    if let Expr::Bin(BinOp::Mul, a, b) = expr {
        let zero = |e: &Expr| zero_throughout(e, &crate::compile::FxMap::default(), zeros);
        if (zero(a) && (b.contains_der() || (any && carried_zero(a, zeros))))
            || (zero(b) && (a.contains_der() || (any && carried_zero(b, zeros))))
        {
            return Expr::Number(0.0);
        }
    }
    expr.map_children(&mut |child| quench_zero_var(child, zeros, any))
}

/// Is this zero because of a variable held at zero, and not because of
/// a literal written into it? The same reading as `zero_throughout`
/// with the literals and the parameters taken out.
fn carried_zero(expr: &Expr, zeros: &std::collections::HashSet<String>) -> bool {
    match expr {
        Expr::Ref(name) => zeros.contains(name.as_str()),
        Expr::Neg(inner) => carried_zero(inner, zeros),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => {
            carried_zero(a, zeros) && carried_zero(b, zeros)
        }
        Expr::Bin(BinOp::Mul, a, b) => carried_zero(a, zeros) || carried_zero(b, zeros),
        Expr::Bin(BinOp::Div, a, _) => carried_zero(a, zeros),
        _ => false,
    }
}

/// Does the expression name anything that is not a parameter? A
/// product of two parameters is a number, and quenching it takes no
/// unknown out of any equation - but it does take a symbol out of the
/// structure, and the machines' complex arithmetic leans on exactly
/// such symbols: `(2/pi)*N.im` with `N.im = 0` is the only place
/// `V_m.im` meets the converter's current once the other product has
/// gone.
fn mentions_unknown(expr: &Expr, params: &crate::compile::FxMap<String, f64>) -> bool {
    names_once(expr)
        .iter()
        .any(|name| !params.contains_key(*name))
}

/// Is every one of these names a parameter? The same question as
/// `mentions_unknown` negated, asked where the caller has already
/// gathered the names and does not want them gathered again - which is
/// also why the two are not one: `mentions_unknown` sorts and drops
/// repeats on the way, and a caller holding a list wants neither the
/// second walk nor the sort.
///
/// Four callers asked this in two opposite spellings, `all` of a
/// positive and `any` of a negative, and reading the two against each
/// other means applying De Morgan at every site to find out whether
/// they agree. They did; the point of one name is that the next reader
/// does not have to check.
///
/// The spelling to watch for is a third one that means something else
/// entirely and looks like the second: `!named.iter().any(|n|
/// params.contains_key(..))` asks whether *none* of the names is a
/// parameter, which is neither this question nor its negation. There is
/// one of those, in `solve_shape_of`, and it is marked where it stands.
pub(in crate::compile) fn all_are_parameters(
    names: &[&str],
    params: &crate::compile::FxMap<String, f64>,
) -> bool {
    names.iter().all(|name| params.contains_key(*name))
}

#[cfg(test)]
mod all_are_parameters_tests {
    use super::all_are_parameters;

    /// The empty case is the one worth a test, and it is the one a
    /// reader is likeliest to decide is a bug: no names at all answers
    /// yes. All four callers want that and none of them says so. A
    /// condition of literals is evaluable, an expression of literals
    /// stands still, an equation of literals is not open - each is the
    /// vacuous answer read as the useful one, and a guard put in front
    /// of it would change all four at once and quietly.
    ///
    /// Repeats are the other half: the answer is blind to them, which is
    /// what lets a caller hand over the list it already gathered rather
    /// than one sorted and thinned on the way.
    #[test]
    fn no_names_is_yes_and_a_repeat_counts_once() {
        let mut params: crate::compile::FxMap<String, f64> = Default::default();
        params.insert("r".to_string(), 1.0);
        params.insert("l".to_string(), 2.0);

        assert!(
            all_are_parameters(&[], &params),
            "nothing is named, so nothing is unknown"
        );
        assert!(all_are_parameters(&["r", "l"], &params), "both are given");
        assert!(
            all_are_parameters(&["r", "r", "l", "r"], &params),
            "a name written four times is the same name"
        );
        assert!(
            !all_are_parameters(&["r", "i", "l"], &params),
            "`i` is given no value, and one is enough"
        );
        assert!(
            !all_are_parameters(&["i"], &params),
            "and it is enough on its own"
        );
    }
}

/// Is this a parameter, or a product holding one, worth exactly zero
/// by name? A literal zero is not: the quasi-static components write
/// `0 * i.re` for the real part of `j*omega*L`, and quenched it takes
/// the current out of the one row that scales it, leaving a block at
/// `1e-5` ohm whose residual rounds to `5.5e-10` against a hundred
/// volts and is refused.
///
/// Nor is a zero element of an array parameter. `r = {0.4, 0, 0}` is a
/// position, and `R.T[2,1] * r[2]` in `frame_b.r_0 = r_0 + R*r` is
/// what index reduction reads to see the orientation in the
/// constraint: quenched, the reduction of `GearConstraint` solved
/// the constraint by dividing by `r[1]` instead and started at `NaN`.
/// A scalar the model declared as a scalar says the term is absent; a
/// component of a vector that happens to be zero in this model says
/// only where the vector points.
fn named_zero(
    expr: &Expr,
    params: &crate::compile::FxMap<String, f64>,
    elements: &std::collections::HashSet<&str>,
) -> bool {
    match expr {
        Expr::Ref(name) => {
            params.get(name.as_str()) == Some(&0.0) && !elements.contains(name.as_str())
        }
        Expr::Neg(inner) => named_zero(inner, params, elements),
        Expr::Bin(BinOp::Mul, a, b) => {
            named_zero(a, params, elements) || named_zero(b, params, elements)
        }
        Expr::Bin(BinOp::Div, a, b) => {
            quench_through_division()
                && named_zero(a, params, elements)
                && not_a_known_zero(b, params)
        }
        _ => false,
    }
}

/// Replace `p * der(x)` by zero wherever `p` is a parameter worth
/// exactly zero, leaving everything else as it stands.
///
/// And `p * x` where `p` is such a parameter by name and `x` names an
/// unknown. A resistance the card leaves at zero writes `i*R = v1 -
/// v2`, and read with the product standing the equation names `i` for
/// the matching while saying nothing about it: the block took it for
/// `i` and Newton was handed a singular row, refused as an
/// underdetermined loop. A parameter does not move over the run, so
/// the term is zero for the whole of it and not only at the point it
/// was read - the relation the model meant is `0 = v1 - v2`, the same
/// one `L * der(i)` with `L = 0` already gave.
pub(in crate::compile) fn quench_zero_der(
    expr: &Expr,
    params: &crate::compile::FxMap<String, f64>,
    elements: &std::collections::HashSet<&str>,
) -> Expr {
    if let Expr::Bin(BinOp::Mul, a, b) = expr {
        let any = quench_zero_terms();
        let reach = |zero: &Expr, other: &Expr| {
            any && named_zero(zero, params, elements) && mentions_unknown(other, params)
        };
        let quenched = (zero_parameter(a, params) && (b.contains_der() || reach(a, b)))
            || (zero_parameter(b, params) && (a.contains_der() || reach(b, a)));
        if quenched {
            return Expr::Number(0.0);
        }
    }
    expr.map_children(&mut |child| quench_zero_der(child, params, elements))
}

#[cfg(test)]
mod zero_if_tests {
    use super::zero_throughout_with;
    use crate::*;
    use oxidelica_parser::BinOp;
    use std::collections::HashSet;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn cond(a: Expr, b: Expr) -> Expr {
        Expr::If(
            std::sync::Arc::new(r("c")),
            std::sync::Arc::new(a),
            std::sync::Arc::new(b),
        )
    }

    fn div(a: Expr, b: Expr) -> Expr {
        Expr::Bin(BinOp::Div, std::sync::Arc::new(a), std::sync::Arc::new(b))
    }

    /// A conditional with zero on both branches is zero with the rule
    /// whatever its condition, one with a live branch is not, and the
    /// old reading (`OXIDELICA_NO_ZERO_IF`) knows no such rule.
    #[test]
    fn a_conditional_zero_on_both_branches_is_zero_throughout() {
        let params: crate::compile::FxMap<String, f64> =
            [("c0".to_string(), 0.0)].into_iter().collect();
        let zeros: HashSet<String> = ["z".to_string()].into_iter().collect();
        let both = cond(Expr::Number(0.0), r("c0"));
        let live = cond(r("z"), r("x"));
        assert!(zero_throughout_with(&both, &params, &zeros, true));
        assert!(!zero_throughout_with(&both, &params, &zeros, false));
        assert!(!zero_throughout_with(&live, &params, &zeros, true));
    }

    /// `0/0` is no number: a denominator the walk reads as zero keeps
    /// the quotient from being called zero, whether the zero comes
    /// through a conditional or through a product of a zero variable.
    #[test]
    fn a_denominator_that_is_zero_throughout_does_not_quench() {
        let params = Default::default();
        let zeros: HashSet<String> = ["z".to_string()].into_iter().collect();
        let by_if = div(r("z"), cond(Expr::Number(0.0), Expr::Number(0.0)));
        let by_product = div(
            r("z"),
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(r("z")),
                std::sync::Arc::new(Expr::Number(2.0)),
            ),
        );
        let live = div(r("z"), r("x"));
        assert!(!zero_throughout_with(&by_if, &params, &zeros, true));
        assert!(!zero_throughout_with(&by_product, &params, &zeros, true));
        assert!(zero_throughout_with(&live, &params, &zeros, true));
    }

    /// A guard written over parameters alone picks its branch, so the
    /// dead branch's `0/0` does not keep a junction capacitance from
    /// being zero (the Spice3 inverters' `cBD`). A guard that names
    /// anything that moves - here `v`, zero at the start - picks
    /// nothing, and the live branch keeps the name out of the zeros.
    #[test]
    fn a_guard_of_parameters_alone_picks_its_branch() {
        use oxidelica_parser::RelOp;
        let params: crate::compile::FxMap<String, f64> =
            [("given".to_string(), 1.0), ("f".to_string(), 0.0)]
                .into_iter()
                .collect();
        let zeros = HashSet::new();
        let dead = div(r("f"), r("f"));
        let by_params = Expr::If(
            std::sync::Arc::new(Expr::Not(std::sync::Arc::new(Expr::Rel(
                RelOp::Gt,
                std::sync::Arc::new(r("given")),
                std::sync::Arc::new(Expr::Number(0.5)),
            )))),
            std::sync::Arc::new(dead.clone()),
            std::sync::Arc::new(Expr::Number(0.0)),
        );
        assert!(zero_throughout_with(&by_params, &params, &zeros, true));
        let by_state = Expr::If(
            std::sync::Arc::new(Expr::Rel(
                RelOp::Gt,
                std::sync::Arc::new(r("v")),
                std::sync::Arc::new(Expr::Number(0.5)),
            )),
            std::sync::Arc::new(r("v")),
            std::sync::Arc::new(Expr::Number(0.0)),
        );
        assert!(!zero_throughout_with(&by_state, &params, &zeros, true));
    }
}

//! Turning a flat model into a plan: matching equations to unknowns,
//! reducing the index, tearing the loops and laying the result out as
//! stages a run can walk.

use crate::*;

mod compile_at;
mod discrete;
mod entry;
mod events;
mod fold;
mod init;
mod limits;
mod modes;
mod names;
mod params;
mod plan;
mod reduce;
mod solve;
mod sort;

// Re-exported under the names the rest of the crate already uses, so
// that moving the band out of this file moves no path anywhere else.
pub use entry::{compile, compile_with_state_swap};
pub use limits::{lower_the_ceiling_here, refuse_when_still_here, CeilingGuard, WhenStillGuard};

pub(crate) use compile_at::compile_at;
pub(crate) use events::indicators::names_time;
pub(crate) use init::newton::expression_text;
// Asked for by one test of the crate root and by nothing else, so the
// name is carried out of the module only where that test exists.
#[cfg(test)]
pub(crate) use reduce::matching::assignment_lines;
pub(crate) use reduce::matching::{partial_sensitivity, SelectionRecord};
use reduce::matching::{CarriedShapes, CarriedSolve};
pub(crate) use sort::equations::derivative_name;

thread_local! {
    /// The shapes worked out by one walk, kept for the walks a retreat
    /// starts again. Every walk begins from the same equations, so an
    /// index below the count they began with (the first field) names
    /// the same equation in each - unless a walk put a hidden
    /// constraint in its place, and the indices it replaced (the last
    /// field, cleared as each walk begins) are neither kept nor read.
    static CARRIED_SHAPES: std::cell::RefCell<CarriedShapes> =
        std::cell::RefCell::new((0, HashMap::new(), Vec::new()));
    /// What an equation solves for, by equation and name, kept for the
    /// walks a retreat starts again on the same terms as the shapes
    /// above: only below their count and never for a replaced index.
    static CARRIED_SOLVED: std::cell::RefCell<HashMap<(usize, String), CarriedSolve>> =
        std::cell::RefCell::new(HashMap::new());
    /// The victims refused to the walk, by the reduction that took them.
    static REFUSED_VICTIMS: std::cell::RefCell<Vec<(usize, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Set by a reduction that found only anchored states and an
    /// earlier free victim on its reach: where the walk should retreat.
    static RETREAT_TO: std::cell::Cell<Option<(usize, String)>> =
        const { std::cell::Cell::new(None) };
    /// The names only a `when` assigns, for the supply of a reduction
    /// to answer their derivative with zero between events.
    pub(crate) static WHEN_STILL: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// Every name a reduction of the present model has settled a
    /// definition for, so that a later reduction can tell a definition
    /// the structure lost from one it never had.
    static EVER_GROUNDED: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// The names whose zero at the start is no start anybody wrote,
    /// kept beside the numbers `values_at_this_point` gives for the one
    /// reader that has to tell the two apart: a divisor that reads zero
    /// at the start is a reason to refuse a definition only where the
    /// zero was written.
    static UNWRITTEN: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// The `stateSelect` each variable of the present model says, by
    /// the position of its literal: never 1, avoid 2, default 3,
    /// prefer 4, always 5. Absent is default.
    static STATE_SELECT: std::cell::RefCell<HashMap<String, f64>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(test)]
mod implied_row_tests {
    // This module asserts about two bands at once, so it stays behind and
    // reads each half where it now lives.
    use crate::compile::reduce::matching::implied_row_said;
    use crate::compile::reduce::once::row_follows_from_aliases;
    use crate::*;
    use oxidelica_parser::BinOp;

    /// The rule is on unless the switch says `0`; `=0` is the one
    /// spelling that must not read as on, and `=1`, which the opt-in
    /// era wrote, keeps meaning on.
    #[test]
    fn the_implied_row_is_on_unless_the_switch_says_zero() {
        assert!(implied_row_said(None));
        assert!(implied_row_said(Some("1")));
        assert!(implied_row_said(Some("")));
        assert!(!implied_row_said(Some("0")));
    }

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn sub(a: &str, b: &str) -> Expr {
        Expr::Bin(
            BinOp::Sub,
            std::sync::Arc::new(r(a)),
            std::sync::Arc::new(r(b)),
        )
    }

    /// The transformer's fourth copy: an earlier reduction left
    /// `w2 - w1 = 0`, the component wrote `w2 = der(g2)`, and the alias
    /// differentiated again gives `der(g2) - w1`. That row is already in
    /// the system and must not be taken for a new one. A row that joins
    /// two classes the equalities keep apart, or a row of another shape,
    /// is not claimed to follow.
    #[test]
    fn a_row_the_equalities_already_give_is_recognised_and_nothing_else_is() {
        let system = vec![
            (sub("w2", "w1"), Expr::Number(0.0)),
            (r("w2"), r("der(g2)")),
            (r("w3"), r("der(g3)")),
            (
                r("v"),
                Expr::Bin(
                    BinOp::Mul,
                    std::sync::Arc::new(r("w1")),
                    std::sync::Arc::new(r("L")),
                ),
            ),
        ];
        assert!(row_follows_from_aliases(&sub("der(g2)", "w1"), &system));
        assert!(row_follows_from_aliases(&sub("w1", "der(g2)"), &system));
        assert!(!row_follows_from_aliases(&sub("der(g3)", "w1"), &system));
        assert!(!row_follows_from_aliases(&sub("v", "w1"), &system));
        let product = Expr::Bin(
            BinOp::Mul,
            std::sync::Arc::new(r("w1")),
            std::sync::Arc::new(r("w2")),
        );
        assert!(!row_follows_from_aliases(&product, &system));
    }

    /// The ladder `PointGravityWithPointMasses2` climbed under the
    /// switch: the order is read from a minted name and from a written
    /// call alike, and from deep inside a row, not only from its top.
    #[test]
    fn the_order_of_a_derivative_is_read_from_names_and_calls() {
        use crate::compile::reduce::matching::highest_derivative_order as order;
        assert_eq!(order(&r("x")), 0);
        assert_eq!(order(&r("der(der(x))")), 2);
        let call = |e: Expr| Expr::Call("der".to_string(), vec![e]);
        assert_eq!(order(&call(r("der(der(x))"))), 3);
        let rung = sub("der(der(a))", "der(der(der(der(r))))");
        assert_eq!(order(&rung), 4);
        let deep = Expr::Bin(
            BinOp::Mul,
            std::sync::Arc::new(r("mu")),
            std::sync::Arc::new(call(call(Expr::Neg(std::sync::Arc::new(r("y")))))),
        );
        assert_eq!(order(&deep), 2);
    }
}

#[cfg(test)]
mod attempt_order_tests {
    // This module asserts about two bands at once, so it stays behind and
    // reads each half where it now lives.
    use crate::compile::limits::MAX_SINGULAR_ATTEMPTS;
    use crate::compile::reduce::matching::attempt_order;

    /// Forty aliases walked before the one member that is not an alias:
    /// in the order of the indices it falls past the ceiling and is
    /// never tried, which is how the planar loops were refused with the
    /// answer in their own subset. Tried after the rest, the aliases
    /// leave it the second place.
    #[test]
    fn an_alias_does_not_crowd_the_answer_past_the_ceiling() {
        let n = 42;
        let visited = vec![true; n];
        let matched_eq: Vec<Option<usize>> = (0..n).map(Some).collect();
        let answer = n - 1;
        let order = attempt_order(0, &visited, &matched_eq, |e| e != answer);
        assert_eq!(order.len(), MAX_SINGULAR_ATTEMPTS);
        assert_eq!(order[0], 0, "the equation stumbled on stays first");
        assert_eq!(order[1], answer);
    }
}

#[cfg(test)]
thread_local! {
    /// How many names the initialisation worked a derivative out for.
    static INIT_DERIVATIVES_WORKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod init_derivative_tests {
    use super::INIT_DERIVATIVES_WORKED;
    use oxidelica_parser::parse_model;

    fn worked(source: &str) -> usize {
        INIT_DERIVATIVES_WORKED.with(|c| c.set(0));
        let model = parse_model(source).unwrap();
        crate::compile(&model).unwrap();
        INIT_DERIVATIVES_WORKED.with(std::cell::Cell::get)
    }

    /// Only a name some initial equation writes `der` of is
    /// differentiated for the start: the table is read nowhere else,
    /// and working out every name the plan computes cost One2
    /// eighteen gigabytes for derivatives nothing asked.
    #[test]
    fn the_start_differentiates_only_the_names_it_is_asked_about() {
        let unasked = "model U Real x; Real y; Real z; \
            initial equation x = 1; equation der(x) = -x; y = sin(x); z = y * y; end U;";
        assert_eq!(worked(unasked), 0);
        let asked = "model A Real x(start = 1); Real y; \
            initial equation der(y) = 0; equation der(x) = 1 - x; y = x * x; end A;";
        assert_eq!(worked(asked), 1);
    }
}

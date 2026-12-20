//! Turning a flat model into a plan: matching equations to unknowns,
//! reducing the index, tearing the loops and laying the result out as
//! stages a run can walk.

mod compile_at;
mod discrete;
mod entry;
mod fold;
mod indicators;
mod init;
mod limits;
mod modes;
mod names;
mod params;
mod plan;
mod reduce;
pub(crate) use reduce::fx::FxMap;
mod solve;
mod sort;

// Re-exported under the names the rest of the crate already uses, so
// that moving the band out of this file moves no path anywhere else.
pub use entry::{compile, compile_with_state_swap};
pub use limits::{lower_the_ceiling_here, refuse_when_still_here, CeilingGuard, WhenStillGuard};

pub(crate) use compile_at::compile_at;
pub(crate) use indicators::names_time;
pub(crate) use init::newton::expression_text;
// Asked for by one test of the crate root and by nothing else, so the
// name is carried out of the module only where that test exists.
#[cfg(test)]
pub(crate) use reduce::matching::assignment_lines;
pub(crate) use reduce::matching::{partial_sensitivity, SelectionRecord};
pub(crate) use sort::equations::derivative_name;

thread_local! {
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
    static STATE_SELECT: std::cell::RefCell<crate::compile::FxMap<String, f64>> =
        std::cell::RefCell::new(crate::compile::FxMap::default());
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

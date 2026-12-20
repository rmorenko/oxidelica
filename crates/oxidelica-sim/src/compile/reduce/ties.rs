//! Breaking the ties index reduction leaves behind: the rules that
//! narrow a set of equally good candidates down to one, and the switch
//! each of them is kept behind so that one binary can produce both
//! numbers of a pair.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the twenty-two names the rest of the planning reads. The three test
//! modules that stood seven thousand lines away from their subject
//! travel with it.

use crate::compile::names::names_once;
use crate::*;

/// What `OXIDELICA_SUPPLY_ONCE` says, with `=5` where it is not set.
pub(in crate::compile) fn supply_once_said() -> String {
    supply_once_reading(std::env::var("OXIDELICA_SUPPLY_ONCE").ok().as_deref())
}

/// The rule a value of the switch names. Unset is `=5`, the ledger and
/// the dependence check together, which is the default since m410: the
/// pair of the final tree gave SMEE_LoadDump and SMPM_OpenCircuit and
/// lost nothing, twice, with two binaries (docs/ANALYSIS.md, m408).
/// `=0` takes both rules back, so that one binary gives both halves of
/// a measurement, and `=1`, `=2` and `=4` keep their meaning.
fn supply_once_reading(said: Option<&str>) -> String {
    said.unwrap_or("5").to_string()
}

/// Whether a member is refused whose supply would differentiate an
/// equation an earlier reduction of the walk already differentiated:
/// `=1` and `=2` (m406), and `=5`, which is `=1` taken first and the
/// dependence check of `=4` after it. The order is the point of `=5`:
/// the literal repeat is answered by the ledger, which is cheap and
/// exact, before the dependence of the rows is read at all, so the
/// check sees only members whose supplies are all new.
pub(in crate::compile) fn refuses_a_repeat_supply(said: &str) -> bool {
    matches!(said, "1" | "2" | "5")
}

/// Whether the supplied rows are checked for dependence on the rows the
/// system already holds: `=4`, and `=5` after the ledger.
fn reads_dependent_rows(said: &str) -> bool {
    matches!(said, "4" | "5")
}

/// Under `OXIDELICA_SUPPLY_ONCE=4` or `=5` (the default), the first row
/// at or past `from` that the linear rows before it already hold, the
/// member's own differentiated row taken with the rest. Off under `=0`,
/// `=1` and `=2`.
///
/// The integer arithmetic of the `hidden` search was tried first and
/// is blind where it matters: the star sum of `SMEE_LoadDump` comes
/// back through `v / L`, a coefficient that is not whole.
pub(in crate::compile) fn dependent_row_check(
    algebraic_eqs: &[(Expr, Expr)],
    member: &Expr,
    unknowns: &[String],
    states: &[String],
    params: &crate::compile::FxMap<String, f64>,
    from: usize,
) -> Option<(usize, (Expr, Expr))> {
    if !reads_dependent_rows(&supply_once_said()) {
        return None;
    }
    let added = (member.clone(), Expr::Number(0.0));
    if std::env::var_os("OXIDELICA_NO_ROW_SHARE").is_some() {
        let mut with_member = algebraic_eqs.to_vec();
        with_member.push(added);
        let row = crate::hidden::dependent_row_real(&with_member, unknowns, states, params, from)?;
        return Some((row, with_member.swap_remove(row)));
    }
    // The member is read after the system rather than appended to a
    // copy of it: the copy was the whole system, once per member.
    let row = crate::hidden::dependent_row_real_with(
        algebraic_eqs,
        Some(&added),
        unknowns,
        states,
        params,
        from,
    )?;
    let found = algebraic_eqs.get(row).cloned().unwrap_or(added);
    Some((row, found))
}

/// Whether a tie at zero slope drops the candidates the constraint does
/// not determine. On by default; `OXIDELICA_NO_TIE_JOINT=1` keeps every
/// candidate in the tie, as before.
pub(in crate::compile) fn tie_drops_the_undetermined() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_JOINT").is_none()
}

/// Whether a member whose differentiated row the system already holds,
/// to the character, is refused. On by default;
/// `OXIDELICA_NO_HELD_ROW=1` takes it back (m603).
pub(in crate::compile) fn refuses_a_held_row() -> bool {
    std::env::var_os("OXIDELICA_NO_HELD_ROW").is_none()
}

/// Where the system already holds `derivative = 0`, compared after
/// simplification: the row a member would add a second time.
pub(in crate::compile) fn held_row(
    algebraic_eqs: &[(Expr, Expr)],
    derivative: &Expr,
) -> Option<usize> {
    let wanted = simplify(derivative);
    algebraic_eqs
        .iter()
        .position(|(l, r)| matches!(r, Expr::Number(z) if *z == 0.0) && simplify(l) == wanted)
}

/// Whether the system already holds both the dummy and the very
/// equation a demotion would give it.
///
/// A state whose derivative the model wrote out and solved leaves that
/// derivative an unknown and its own row in the system - `f = d*der(s)`
/// leaves `der(s)` and `der(s) = f/d` - and the state equation a
/// demotion pushes is that row again. Pushed a second time it makes two
/// unknowns of one name and two copies of one row, a dependent pair the
/// matching cannot cover, and since a name is looked up by its first
/// place the copy left out is the one the ledger reads.
///
/// Both halves have to hold, and the name alone is not enough: only the
/// exact row counts, because a row naming the dummy with a different
/// right-hand side is a relation the system does not yet hold. The row
/// is taken in either orientation, since nothing says which side of an
/// equation the model wrote the name on.
pub(in crate::compile) fn system_holds_the_dummy(
    dummy: &str,
    victim_rhs: &Expr,
    unknowns: &[String],
    algebraic_eqs: &[(Expr, Expr)],
) -> bool {
    unknowns.iter().any(|u| u == dummy) && {
        let named = Expr::Ref(dummy.to_string());
        let wanted = simplify(victim_rhs);
        algebraic_eqs.iter().any(|(l, r)| {
            (l == &named && simplify(r) == wanted) || (r == &named && simplify(l) == wanted)
        })
    }
}

#[cfg(test)]
mod system_holds_the_dummy_tests {
    use super::system_holds_the_dummy;
    use oxidelica_parser::Expr;

    fn named(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    /// The row counts whichever side of it the name was written on, and
    /// the right-hand side has to be the one a demotion would give.
    #[test]
    fn the_exact_row_counts_on_either_side_and_another_right_hand_side_does_not() {
        let unknowns = vec!["other".to_string(), "der(s)".to_string()];
        let rhs = Expr::Number(2.0);

        let forwards = vec![(named("der(s)"), Expr::Number(2.0))];
        assert!(system_holds_the_dummy("der(s)", &rhs, &unknowns, &forwards));

        let backwards = vec![(Expr::Number(2.0), named("der(s)"))];
        assert!(system_holds_the_dummy(
            "der(s)", &rhs, &unknowns, &backwards
        ));

        let another = vec![(named("der(s)"), Expr::Number(3.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &another),
            "a row with another right-hand side is not this row"
        );

        let someone_else = vec![(named("other"), Expr::Number(2.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &someone_else),
            "a row naming somebody else is not this row either"
        );

        // The same two readings from the other end: a row that carries
        // the right-hand side a demotion would give, and determines
        // somebody else with it. Each side has to match the name and
        // the expression together, or a shared expression would answer
        // for a name nobody wrote down.
        let shared_rhs = vec![(Expr::Number(2.0), named("other"))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &shared_rhs),
            "another name determined by the same expression is not this row"
        );
    }

    /// The name has to be an unknown as well. A row may stand in the
    /// system with nothing holding the name it determines, and then a
    /// demotion still has an unknown to push - so the row alone is not
    /// the answer.
    #[test]
    fn a_row_held_for_a_name_that_is_no_unknown_is_not_enough() {
        let rhs = Expr::Number(2.0);
        let holds_the_row = vec![(named("der(s)"), Expr::Number(2.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &["other".to_string()], &holds_the_row),
            "the row is there, the unknown is not"
        );
        assert!(
            system_holds_the_dummy("der(s)", &rhs, &["der(s)".to_string()], &holds_the_row),
            "with the unknown as well, the same row answers"
        );
    }
}

#[cfg(test)]
mod held_row_tests {
    use super::held_row;
    use oxidelica_parser::{BinOp, Expr};

    /// The translation's differentiated position row reached by a
    /// second reduction is found where the first one put it, and a row
    /// with another right-hand side is not taken for it.
    #[test]
    fn a_row_already_held_is_found_and_another_is_not() {
        let row = Expr::Bin(
            BinOp::Sub,
            std::sync::Arc::new(Expr::Ref("m1.v_0[1]".into())),
            std::sync::Arc::new(Expr::Ref("der(ft.frame_a.r_0[1])".into())),
        );
        let eqs = vec![
            (Expr::Ref("x".into()), Expr::Number(1.0)),
            (row.clone(), Expr::Number(0.0)),
        ];
        assert_eq!(held_row(&eqs, &row), Some(1));
        let other = vec![(row.clone(), Expr::Number(2.0))];
        assert_eq!(held_row(&other, &row), None);
    }
}

/// Whether a demoted state whose dummy and defining row the system
/// already holds is given them only once. On by default;
/// `OXIDELICA_NO_DUMMY_ONCE=1` pushes them again, as before, so that
/// one binary gives both halves of a measurement.
pub(in crate::compile) fn dummy_once() -> bool {
    std::env::var_os("OXIDELICA_NO_DUMMY_ONCE").is_none()
}

/// Whether a reduction's candidate definition that the parameters fold
/// to a number is taken as that number. On by default;
/// `OXIDELICA_NO_CONSTANT_CANDIDATES=1` reads it as written.
pub(in crate::compile) fn constant_candidates() -> bool {
    std::env::var_os("OXIDELICA_NO_CONSTANT_CANDIDATES").is_none()
}

/// Whether a weight read through the definitions at a re-selection is
/// taken for a relative change of the candidate rather than an absolute
/// one. On by default; `OXIDELICA_NO_THROUGH_RELATIVE=1` reads the
/// absolute slope, as before.
///
/// Such a weight is the residual's slope in the candidate, so its unit
/// is the residual's over the candidate's, and two candidates of
/// different kinds are compared in different units. `SMPM_Braking`
/// re-selects at t = 9e-4 on `spacePhasor_s.i_[2] + lssigma...i_[2] = 0`
/// and weighs the stator current at 1.0 per ampere against the rotor
/// angle at 6.99 per radian, through the rotation matrix. The angle
/// stands at 0.14 rad: for a change of either by its own size, the
/// current moves the row seven times more than the angle does. Taken by
/// the absolute slope the angle went, the next block lost its rotor
/// voltage row and the run was refused as a singular Jacobian
/// (docs/ANALYSIS.md, m552).
pub(in crate::compile) fn through_weight_relative() -> bool {
    std::env::var_os("OXIDELICA_NO_THROUGH_RELATIVE").is_none()
}

/// A slope taken for a relative change of the candidate: the slope times
/// the candidate's own size. A size that is not known leaves the slope as
/// it was, rather than reading as a zero that would put the candidate out
/// of the running.
pub(in crate::compile) fn relative_weight(slope: f64, value: Option<f64>) -> f64 {
    match value {
        Some(v) if v.is_finite() => slope * v.abs(),
        _ => slope,
    }
}

/// Whether a candidate the parameters fold to zero keeps its definition
/// while it still reads an unknown nothing has valued. On by default;
/// `OXIDELICA_NO_FOLD_KEEPS_UNKNOWNS=1` folds it to zero, as before.
pub(in crate::compile) fn fold_keeps_unknowns() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_KEEPS_UNKNOWNS").is_none()
}

/// Whether folding a candidate to `value` would forget an unknown it
/// reads: the value is zero and one of the names it reads is an unknown
/// that no fold has given a number.
pub(in crate::compile) fn zero_forgets_an_unknown(
    value: f64,
    reads: &[String],
    unknowns: &super::fx::FxSet<&str>,
    known: &super::fx::FxMap<String, f64>,
) -> bool {
    value == 0.0
        && reads
            .iter()
            .any(|r| unknowns.contains(r.as_str()) && !known.contains_key(r))
}

/// Whether a reduction refuses a definition whose divisor reads zero at
/// the start. On by default; `OXIDELICA_NO_START_DIVISORS=1` keeps
/// every definition, as before.
pub(in crate::compile) fn start_divisors_read() -> bool {
    std::env::var_os("OXIDELICA_NO_START_DIVISORS").is_none()
}

/// Whether a tie is weighed with the unknowns that have no start given
/// the value their equations work out to at the start. On by default;
/// `OXIDELICA_NO_DERIVATIVES_AT_REDUCTION=1` weighs with the starts
/// alone, as before, so that one binary gives both halves of a
/// measurement.
pub(in crate::compile) fn derivatives_at_reduction() -> bool {
    std::env::var_os("OXIDELICA_NO_DERIVATIVES_AT_REDUCTION").is_none()
}

/// The start values, and beside them every unknown without a start
/// that one of `defining` works out from what is already held.
///
/// What this is for is the derivative names index reduction makes:
/// `der(r1.phi)` is defined by the former state equation as `r1.w`,
/// and the derivatives differentiated constraints pass on read it in
/// turn, but none of them was ever declared, so none has a start. A
/// name that has a start keeps it - this adds values where there were
/// none and changes none - and a definition that cannot be read, or
/// reads to something not finite, gives nothing rather than a guess.
pub(in crate::compile) fn held_at_start(
    start_env: &crate::compile::FxMap<String, f64>,
    defining: &[(String, std::sync::Arc<Expr>, usize)],
    at_time: f64,
    programs: &HashMap<String, ClassDef>,
) -> crate::compile::FxMap<String, f64> {
    let mut held = start_env.clone();
    loop {
        let mut progress = false;
        for (name, expr, _) in defining {
            if held.contains_key(name) {
                continue;
            }
            if !names_once(expr).iter().all(|r| held.contains_key(*r)) {
                continue;
            }
            let value = eval(
                expr,
                &EvalCtx {
                    vars: &held,
                    time: at_time,
                    programs: Some(programs),
                    depth: 0,
                },
            );
            if let Ok(value) = value {
                if value.is_finite() {
                    held.insert(name.clone(), value);
                    progress = true;
                }
            }
        }
        if !progress {
            return held;
        }
    }
}

/// The candidates of a tie that `weigh` finds the constraint
/// determines, in their order. A weight is zero when it is a millionth
/// of the heaviest or less - the weights are differences, and a
/// candidate the constraint misses reads as rounding beside one it
/// holds. Every candidate is kept where any weight is not known or
/// where none is above zero, so the tie is never emptied.
pub(in crate::compile) fn drop_the_undetermined(
    candidates: Vec<String>,
    weigh: impl Fn(&str) -> Option<f64>,
) -> Vec<String> {
    let mut weights = Vec::with_capacity(candidates.len());
    for name in &candidates {
        match weigh(name) {
            Some(w) => weights.push(w.abs()),
            None => return candidates,
        }
    }
    let heaviest = weights.iter().copied().fold(0.0f64, f64::max);
    if heaviest == 0.0 {
        return candidates;
    }
    let kept: Vec<String> = candidates
        .into_iter()
        .zip(weights)
        .filter(|(_, w)| *w > 1e-6 * heaviest)
        .map(|(name, _)| name)
        .collect();
    // The doc above promises the tie is never emptied. It holds by
    // construction: `heaviest` is above zero by the test before this, so
    // the candidate weighing it clears `1e-6 * heaviest` and survives.
    // Asserted because nothing downstream would report the breach - the
    // walk reads an empty tie as "no candidate determined", which is a
    // legitimate state, so a changed factor or a `>` turned `>=` would
    // quietly demote the wrong name instead of failing.
    debug_assert!(
        !kept.is_empty(),
        "drop_the_undetermined emptied a tie, which the weights cannot do"
    );
    kept
}

/// Whether a tie the joint weights could not read is narrowed to the
/// candidates the constraint determines with the cone held beside it.
/// On by default; `OXIDELICA_NO_TIE_BORDERED=1` leaves such a tie to the
/// walk, as before, so that one binary gives both halves of a
/// measurement.
pub(in crate::compile) fn tie_bordered() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_BORDERED").is_none()
}

/// Keep the candidates the bordered Jacobian says are determined. Any
/// that cannot be read leaves the tie as it was, and so does a test
/// that would leave nothing.
pub(in crate::compile) fn drop_the_unbordered(
    candidates: Vec<String>,
    determines: impl Fn(&str) -> Option<bool>,
) -> Vec<String> {
    let mut verdicts = Vec::with_capacity(candidates.len());
    for name in &candidates {
        match determines(name) {
            Some(v) => verdicts.push(v),
            None => return candidates,
        }
    }
    if !verdicts.iter().any(|v| *v) {
        return candidates;
    }
    let kept: Vec<String> = candidates
        .into_iter()
        .zip(verdicts)
        .filter(|(_, v)| *v)
        .map(|(name, _)| name)
        .collect();
    // The doc above promises a test that would leave nothing leaves the
    // tie as it was. It holds by construction: the check before this
    // returned early unless some verdict reads true, and a true verdict
    // keeps its candidate. Asserted for the same reason as
    // `drop_the_undetermined`: an empty tie is a legitimate state
    // downstream, so the breach would never be reported on its own.
    debug_assert!(
        !kept.is_empty(),
        "drop_the_unbordered emptied a tie, which a true verdict cannot do"
    );
    kept
}

/// Whether a bordered tie still open prefers the candidates no earlier
/// reduction weighed. On by default; `OXIDELICA_NO_TIE_FRESH=1` leaves
/// such a tie to the walk, so that one binary gives both halves.
pub(in crate::compile) fn tie_fresh() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_FRESH").is_none()
}

/// Among candidates the constraint determines alike, keep those no
/// earlier reduction weighed. A candidate that lost an earlier tie is
/// bound by that tie's constraint to the state it demoted, and taking
/// it now demotes both halves of a pair whose sum is already held, so
/// the block the pair lands in reads the same row twice. A tie with
/// nothing fresh in it is left as it was.
pub(in crate::compile) fn prefer_the_fresh(
    candidates: Vec<String>,
    weighed_before: impl Fn(&str) -> bool,
) -> Vec<String> {
    let fresh: Vec<String> = candidates
        .iter()
        .filter(|name| !weighed_before(name))
        .cloned()
        .collect();
    if fresh.is_empty() {
        candidates
    } else {
        fresh
    }
}

/// The names read by whatever defines `name`, in the order they are
/// written; nothing, where nothing defines it.
///
/// Three walks over the same graph ask this question. Two are below in
/// `choose_the_victim` - the one that finds the reachable states and the
/// one that finds the spent ones - and `cone_of` in `sensitivity.rs` asks
/// it a third time in its own spelling, where it wants the definition
/// itself and not only the names it reads.
///
/// The second arm is a fix that had to be threaded through all three,
/// and the comment at the first walk says what half a threading costs: a
/// name an equation *determines without defining* is reached only
/// through that arm, and a walk missing it stops at the current and
/// never sees the flux behind it, so a constraint that does pin a state
/// is reported as pinning none. Kept in one place so that the next arm
/// cannot be added to two walks out of three.
///
/// The precedence is silent and load-bearing: a name in both maps is
/// answered by its explicit definition, and the implicit equation is not
/// consulted. So is the order - the walks below push this answer onto a
/// queue, and the order it comes off the queue in decides which of two
/// equally sensitive states is demoted.
pub(in crate::compile) fn reads_behind(
    name: &str,
    alg_defs: &HashMap<String, Expr>,
    implicit_defs: &HashMap<String, (Expr, Expr)>,
) -> Vec<String> {
    let mut named = Vec::new();
    if let Some(definition) = alg_defs.get(name) {
        definition.collect_refs(&mut named);
    } else if let Some((l, r)) = implicit_defs.get(name) {
        l.collect_refs(&mut named);
        r.collect_refs(&mut named);
    }
    named.into_iter().map(str::to_string).collect()
}

#[cfg(test)]
mod held_tests {
    use super::held_at_start;
    use crate::*;
    use oxidelica_parser::BinOp;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, std::sync::Arc::new(a), std::sync::Arc::new(b))
    }

    /// A derivative name earlier reductions made has no start, and the
    /// equation defining it gives it one - read in whatever order the
    /// definitions come, since one may read another written later.
    /// What has a start keeps it, what reads a name nothing holds gets
    /// nothing, and a value that is not finite is not a value.
    #[test]
    fn the_names_without_a_start_are_given_what_their_equations_work_out_to() {
        let start: crate::compile::FxMap<String, f64> =
            [("x".to_string(), 2.0), ("kept".to_string(), 7.0)]
                .into_iter()
                .collect();
        let defining = vec![
            // Reads `der(x)`, which is defined only below.
            (
                "der(v)".to_string(),
                bin(BinOp::Add, r("der(x)"), Expr::Number(1.0)),
                0,
            ),
            (
                "der(x)".to_string(),
                bin(BinOp::Mul, r("x"), Expr::Number(3.0)),
                1,
            ),
            ("kept".to_string(), Expr::Number(-1.0), 2),
            ("lost".to_string(), r("nobody"), 3),
            (
                "infinite".to_string(),
                bin(
                    BinOp::Div,
                    Expr::Number(1.0),
                    bin(BinOp::Sub, r("x"), r("x")),
                ),
                4,
            ),
        ];
        let defining: Vec<(String, std::sync::Arc<Expr>, usize)> = defining
            .into_iter()
            .map(|(name, expr, source)| (name, std::sync::Arc::new(expr), source))
            .collect();
        let held = held_at_start(&start, &defining, 0.0, &HashMap::new());
        assert_eq!(held.get("der(x)"), Some(&6.0));
        assert_eq!(held.get("der(v)"), Some(&7.0));
        assert_eq!(held.get("kept"), Some(&7.0));
        assert_eq!(held.get("lost"), None);
        assert_eq!(held.get("infinite"), None);
        assert_eq!(held.len(), 4);
    }
}

#[cfg(test)]
mod tie_tests {
    use super::{
        drop_the_unbordered, drop_the_undetermined, prefer_the_fresh, reads_behind,
        relative_weight, zero_forgets_an_unknown,
    };
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::HashMap;
    use std::sync::Arc;

    #[test]
    fn a_through_weight_is_read_for_the_candidates_own_size() {
        // SMPM_Braking at t = 9e-4: the stator current weighs 1.0 per
        // ampere at 88.52 A, the rotor angle 6.99 per radian at 0.1413
        // rad (the probe printed 88.52 and 0.987 read relatively).
        let current = relative_weight(1.0, Some(-88.52));
        let angle = relative_weight(6.986, Some(0.1413));
        assert!(current > angle * 10.0, "{current} against {angle}");
        // A size not known is no zero: the slope stands.
        assert_eq!(relative_weight(6.986, None), 6.986);
        assert_eq!(relative_weight(6.986, Some(f64::NAN)), 6.986);
    }

    #[test]
    fn a_fold_to_zero_does_not_forget_an_unvalued_unknown() {
        // `V_m.im = (2/pi)*N.im*i` with `N.im` a zero parameter: the
        // winding current `i` is an unknown nothing has valued, so the
        // candidate keeps its definition rather than becoming 0.
        let unknowns: crate::compile::reduce::fx::FxSet<&str> = ["i"].into_iter().collect();
        let reads = vec!["N.im".to_string(), "i".to_string()];
        let mut known = crate::compile::reduce::fx::FxMap::default();
        assert!(zero_forgets_an_unknown(0.0, &reads, &unknowns, &known));
        // A nonzero fold forgets nothing it was not already given.
        assert!(!zero_forgets_an_unknown(2.0, &reads, &unknowns, &known));
        // Once the current itself has been folded, the zero is honest.
        known.insert("i".to_string(), 0.0);
        assert!(!zero_forgets_an_unknown(0.0, &reads, &unknowns, &known));
        // Parameters alone are no unknowns.
        let only_params = vec!["N.im".to_string()];
        assert!(!zero_forgets_an_unknown(
            0.0,
            &only_params,
            &unknowns,
            &Default::default()
        ));
    }

    #[test]
    fn an_open_tie_prefers_what_no_earlier_reduction_weighed() {
        let before = |name: &str| name != "ex";
        assert_eq!(
            prefer_the_fresh(names(&["re", "ex", "cage"]), before),
            names(&["ex"])
        );
        let all_old = |_: &str| true;
        assert_eq!(
            prefer_the_fresh(names(&["re", "cage"]), all_old),
            names(&["re", "cage"])
        );
    }

    #[test]
    fn a_bordered_tie_keeps_the_determined_and_leaves_a_blind_one_whole() {
        let verdict = |name: &str| Some(name != "im");
        assert_eq!(
            drop_the_unbordered(names(&["im", "re", "ex"]), verdict),
            names(&["re", "ex"])
        );
        let blind = |name: &str| if name == "re" { None } else { Some(false) };
        assert_eq!(
            drop_the_unbordered(names(&["im", "re"]), blind),
            names(&["im", "re"])
        );
        let none = |_: &str| Some(false);
        assert_eq!(drop_the_unbordered(names(&["im"]), none), names(&["im"]));
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_tie_keeps_only_what_the_constraint_determines() {
        let weights = |name: &str| match name {
            "z" => Some(-3.0),
            "a" => Some(0.0),
            _ => Some(2e-15),
        };
        assert_eq!(
            drop_the_undetermined(names(&["z", "b", "a"]), weights),
            names(&["z"])
        );
    }

    #[test]
    fn a_tie_is_left_whole_where_a_weight_is_not_known_or_none_is_above_zero() {
        let unknown = |name: &str| if name == "b" { None } else { Some(1.0) };
        assert_eq!(
            drop_the_undetermined(names(&["a", "b"]), unknown),
            names(&["a", "b"])
        );
        let nothing = |_: &str| Some(0.0);
        assert_eq!(
            drop_the_undetermined(names(&["a", "b"]), nothing),
            names(&["a", "b"])
        );
    }

    // The two tests below pin the cutoff itself, which nothing pinned
    // before: `cargo mutants` turned the `>` into `>=` and the `*` into
    // `/` in this filter and the whole suite stayed green, so the factor
    // and the comparison were free to drift. Each test holds one half of
    // what the doc above promises - "a millionth of the heaviest or
    // less" - and each is chosen so that only its own half can fail it.

    #[test]
    fn a_weight_at_exactly_a_millionth_of_the_heaviest_is_zero_and_goes() {
        // The doc says "or less", so the candidate sitting exactly on the
        // cutoff is dropped, not kept. The heaviest is one, which makes
        // the cutoff `1e-6 * 1.0` - exact in binary, the same value as the
        // literal - so the boundary is a real boundary and not a rounding.
        let on_the_cutoff = |name: &str| match name {
            "one" => Some(1.0),
            _ => Some(1e-6),
        };
        assert_eq!(
            drop_the_undetermined(names(&["one", "edge"]), on_the_cutoff),
            names(&["one"])
        );
    }

    #[test]
    fn the_millionth_is_of_the_heaviest_so_the_cutoff_scales_with_it() {
        // A thousand-fold heaviest puts the cutoff at a thousandth, so a
        // weight of a millionth is rounding beside it and goes. Said the
        // other way: the millionth is a share of the heaviest, not a floor
        // that the heaviest divides - with the heaviest at one the two
        // readings agree, which is why the case above cannot catch this.
        let far_from_one = |name: &str| match name {
            "heavy" => Some(1000.0),
            _ => Some(1e-6),
        };
        assert_eq!(
            drop_the_undetermined(names(&["heavy", "small"]), far_from_one),
            names(&["heavy"])
        );
    }

    /// What `reads_behind` promises, asserted on it rather than through
    /// one of the walks. Both walks in `choose_the_victim` were routed
    /// onto it in one step, and three of its four properties are silent
    /// in the code: that the implicit arm reads *both* sides, that an
    /// explicit definition wins over an implicit equation for the same
    /// name, and that a name nothing defines is an empty answer rather
    /// than a refusal.
    ///
    /// The order matters and is the fourth: the walks push this answer
    /// onto a queue, and the order names come off it decides which of
    /// two equally sensitive states is demoted. So the answer is
    /// asserted as a sequence and not as a set. Watched: reading only
    /// `l` of the implicit pair gives `["flux"]`, and swapping the two
    /// arms gives `["x", "y"]` for the name defined twice.
    #[test]
    fn a_names_definition_is_read_explicit_first_and_both_sides_of_an_implicit() {
        let plus = |l: &str, r: &str| {
            Expr::Bin(
                BinOp::Add,
                Arc::new(Expr::Ref(l.to_string())),
                Arc::new(Expr::Ref(r.to_string())),
            )
        };
        let mut alg: HashMap<String, Expr> = HashMap::new();
        alg.insert("u".to_string(), plus("two", "x"));
        alg.insert("both".to_string(), Expr::Ref("explicit".to_string()));
        let mut implicit: HashMap<String, (Expr, Expr)> = HashMap::new();
        implicit.insert(
            "current".to_string(),
            (Expr::Ref("flux".to_string()), plus("r", "i")),
        );
        implicit.insert(
            "both".to_string(),
            (Expr::Ref("x".to_string()), Expr::Ref("y".to_string())),
        );

        assert_eq!(
            reads_behind("u", &alg, &implicit),
            vec!["two", "x"],
            "an explicit definition, in the order it is written"
        );
        assert_eq!(
            reads_behind("current", &alg, &implicit),
            vec!["flux", "r", "i"],
            "both sides of the implicit equation, left before right"
        );
        assert_eq!(
            reads_behind("both", &alg, &implicit),
            vec!["explicit"],
            "defined twice: the explicit definition answers and the \
             implicit equation is not consulted"
        );
        assert!(
            reads_behind("stranger", &alg, &implicit).is_empty(),
            "nothing defines it, so the walk has nowhere to go from it"
        );
    }
}

#[cfg(test)]
mod supply_once_tests {
    use super::{reads_dependent_rows, refuses_a_repeat_supply, supply_once_reading};

    /// The chain is the default: nothing said is `=5`, both rules on,
    /// and `=0` is the one value that takes both back.
    #[test]
    fn the_chain_is_on_unless_said_otherwise() {
        let unset = supply_once_reading(None);
        assert!(refuses_a_repeat_supply(&unset), "ledger by default");
        assert!(reads_dependent_rows(&unset), "dependence by default");
        let off = supply_once_reading(Some("0"));
        assert!(!refuses_a_repeat_supply(&off));
        assert!(!reads_dependent_rows(&off));
    }

    /// `=5` is both rules, the ledger's and the dependence check's, and
    /// the values before it keep meaning what they meant: `=4` reads
    /// dependence and lets a literal repeat through, `=1` and `=2` the
    /// other way round, and nothing set is neither.
    ///
    /// That the ledger answers first is the order of the walk itself -
    /// a repeat returns from the supply loop before the member's rows
    /// are put to the check - and no model small enough to stand here
    /// tells the order apart from the union; the corpus pair is its
    /// judge (docs/ANALYSIS.md, m408).
    #[test]
    fn five_is_the_ledger_and_the_dependence_check_together() {
        for (said, repeat, dependent) in [
            ("", false, false),
            ("0", false, false),
            ("1", true, false),
            ("2", true, false),
            ("4", false, true),
            ("5", true, true),
        ] {
            assert_eq!(
                refuses_a_repeat_supply(said),
                repeat,
                "ledger under {said:?}"
            );
            assert_eq!(
                reads_dependent_rows(said),
                dependent,
                "dependence under {said:?}"
            );
        }
    }
}

//! Integration: the point evaluation every method shares, the
//! implicit blocks, and the choice of which method runs.

use crate::*;

/// The relative size of the finite-difference step the Jacobian is
/// built with. `1e-8` is the textbook choice for a first difference
/// in double precision; the switch exists so that a probe and the
/// code it is probing come from one binary.
fn fd_step_scale() -> f64 {
    static S: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *S.get_or_init(|| {
        std::env::var("OXIDELICA_FD_STEP")
            .ok()
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|x| x.is_finite() && *x > 0.0)
            .unwrap_or(1e-8)
    })
}

/// Whether the smallest step is read from the clock rather than from
/// the horizon. On by default since 2026-11-02, because the horizon's
/// floor made `SoftStarter` reach 4.498 with a stop of 6 and die at
/// 1.983 with a stop of 10 on the same physics.
/// `OXIDELICA_STEP_FLOOR_BY_T=off` takes the old reading back, so that
/// one binary gives both halves of a measurement.
fn step_floor_by_t() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OXIDELICA_STEP_FLOOR_BY_T").map_or(true, |v| v != "off"))
}

/// The step below which a run gives up, and the one below which a
/// chosen selection stalls to be chosen again (five times the first,
/// the ratio the horizon's thresholds kept).
///
/// The old reading, `stop * 1e-14`, made the floor a property of the
/// number asked for on the command line: `SoftStarter` with a stop of
/// 6 reached 4.498 and with a stop of 10 died at 1.983 on the same
/// physics. What the floor exists to catch is a step that no longer
/// moves the clock, which is a property of `t`: `t + h` cannot be told
/// from `t` once `h` is within a few units of the last place of `t`.
/// Eight such units is the margin taken - small enough that a step the
/// clock can still resolve is never refused, large enough that the
/// step is not lost to the rounding of `t + h` itself.
///
/// Only while the clock still stands at the run's start, where `t` may
/// be zero and that reading no floor at all, is the floor held up by
/// the starting step scaled down by fourteen orders. The starting step
/// is `min(Interval, stop - t0)`, with `Interval` 1e-3 where the model
/// names none, so on that first instant the horizon is still seen in
/// the floor for every model whose `stop - t0` is below its `Interval`:
/// there it reads `stop * 1e-14`, exactly the old floor, and nowhere
/// above it while `stop - t0` is at least 1e-12. Below that the clamp
/// of the starting step to 1e-12 lifts it over the horizon's reading,
/// by 1e-12 / (stop - t0); the shortest horizon in the library is
/// 1e-11, ten times clear. Past the first accepted step it is the
/// clock alone, whatever the horizon.
pub(crate) fn step_floor(stop: f64, t: f64, t0: f64, h_start: f64) -> (f64, f64) {
    step_floor_reading(step_floor_by_t(), stop, t, t0, h_start)
}

fn step_floor_reading(by_t: bool, stop: f64, t: f64, t0: f64, h_start: f64) -> (f64, f64) {
    if !by_t {
        return (stop * 1e-14, stop * 5e-14);
    }
    const ULPS: f64 = 8.0;
    let by_clock = t.abs() * f64::EPSILON * ULPS;
    let give_up = if t == t0 {
        by_clock.max(h_start * 1e-14)
    } else {
        by_clock
    };
    (give_up, 5.0 * give_up)
}

/// Whether an inner assignment of a torn block that comes out not a
/// number makes the whole point one that is not, as a residual that is
/// not a number does. On by default; `OXIDELICA_NO_INNER_NAN_EDGE=1`
/// gives the old reading, for both halves of a measurement from one
/// binary.
fn inner_nan_edge() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NO_INNER_NAN_EDGE").is_none())
}

/// Whether an inner value that is not a number counts as an edge of
/// the inner assignments' own even where a residual is not a number
/// too, as it did first. Off by default; `OXIDELICA_INNER_EDGE_WIDE=1`
/// gives the wide reading back, for both halves of a measurement from
/// one binary.
fn inner_edge_wide() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_INNER_EDGE_WIDE").is_some())
}

/// Whether to leave a finite-difference column that came back all
/// zeros alone instead of asking it again with a larger step. Off by
/// default; the switch exists so that the two halves of a measurement
/// come from one binary.
fn fd_growth_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_FD_GROWTH").is_some())
}

/// Whether the zero ladder stops at the first step that moves a row
/// at all, as it did before it learned to read a move inside the
/// rounding of the row as no move. Off by default; the switch exists so
/// that the two halves of a measurement come from one binary.
fn fd_growth_past_rounding_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_GROWTH_PAST_ROUNDING").is_some())
}

/// Whether a step either adaptive solver rejects may leave the
/// algebraic blocks warm-started from the roots its trial found. Off by
/// default; the switch exists so that the two halves of a measurement
/// come from one binary.
pub(crate) fn reject_keeps_guess() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_REJECT_KEEPS_GUESS").is_some())
}

/// Whether to leave a finite-difference column whose difference sits
/// inside the rounding of its rows alone instead of asking it again
/// from further away. Off by default; the switch exists so that the
/// two halves of a measurement come from one binary.
fn fd_noise_ladder_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_FD_NOISE_LADDER").is_some())
}

/// How many units in the last place of a row's loudest term a
/// difference may move by and still be read as that term's rounding.
/// Measured on the small tee of m321: 16, 64 and 256 all run it and
/// 1000 does not; the middle of the working band is taken.
const FD_NOISE_ULPS: f64 = 64.0;

/// Whether a perturbed residual `moved` differs from `base` only by
/// the rounding of the loudest term each row met on the way, `loud`.
/// A column that did not move at all is the other ladder's case and
/// answers no here.
fn moved_only_by_rounding(moved: &[f64], base: &[f64], loud: &[f64]) -> bool {
    moved.iter().zip(base).any(|(p, b)| p != b)
        && moved
            .iter()
            .zip(base)
            .zip(loud)
            .all(|((p, b), l)| (p - b).abs() <= FD_NOISE_ULPS * f64::EPSILON * l.abs().max(b.abs()))
}

/// Whether the slopes read from a step `h` and from twice as far agree:
/// a straight line reads the same from both, rounding and an extremum
/// do not.
fn slopes_agree(near: &[f64], far: &[f64], base: &[f64], h: f64) -> bool {
    near.iter().zip(far).zip(base).all(|((near, far), base)| {
        let a = (near - base) / h;
        let b = (far - base) / (h * 2.0);
        (a - b).abs() <= 0.25 * a.abs().max(b.abs())
    })
}

/// Whether to print the Newton iteration of every algebraic block.
///
/// What a block does before it refuses is the only thing that says
/// which refusal it is owed - a step into a domain's edge, a swing
/// between two points and a residual sitting on the floor of the
/// arithmetic all end at the same message. Read once: the answer
/// cannot change during a run, and the question is asked inside the
/// solver's innermost loop.
fn newton_trail() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NEWTON_TRAIL").is_some())
}

/// Whether a block refused as underdetermined prints what it was
/// refused on: each unknown with its value, the column of the raw and
/// of the scaled Jacobian it owns, and the smallest pivot of both.
/// The refusal names the block and carries no numbers, and two
/// families that end at it - a capacitance that is zero at the start
/// and a machine whose air gap nothing pins - cannot be told apart
/// without them. Print only: off by default, and on it reads nothing
/// the refusal does not already hold.
fn underdet_detail() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_UNDERDET_DETAIL").is_some())
}

/// The print `OXIDELICA_UNDERDET_DETAIL` asks for, to stderr.
fn print_underdetermined(
    names: &[&str],
    v: &[f64],
    raw: &[Vec<f64>],
    scaled: &[Vec<f64>],
    t: f64,
    sources: (&[String], &[String]),
) {
    for line in underdetermined_lines(names, v, raw, scaled, t) {
        eprintln!("{line}");
    }
    for line in underdetermined_sources(sources.0, sources.1) {
        eprintln!("{line}");
    }
}

/// The same print for a loop refused as stuck rather than as
/// underdetermined: the Jacobian it last stood on, scaled as the
/// underdetermined test scales it, and the rows by their equations.
fn print_stuck(
    names: &[&str],
    v: &[f64],
    raw: &[Vec<f64>],
    t: f64,
    sources: (&[String], &[String]),
) {
    for line in stuck_lines(names, v, raw, t, sources) {
        eprintln!("{line}");
    }
}

/// The lines of that print.
fn stuck_lines(
    names: &[&str],
    v: &[f64],
    raw: &[Vec<f64>],
    t: f64,
    sources: (&[String], &[String]),
) -> Vec<String> {
    let mut scaled = raw.to_vec();
    crate::linear::equilibrate_both(&mut scaled, columns_first());
    let mut lines = underdetermined_lines(names, v, raw, &scaled, t);
    lines.extend(underdetermined_sources(sources.0, sources.1));
    lines
}

/// What each row of a refused block was built from, as the flat model
/// spells it: the residual of row `i`, and each inner assignment the
/// residuals read through. The numbers above say a row does not move
/// along a column; these say which equation the row is, so that why it
/// does not move can be read off the equation rather than guessed.
fn underdetermined_sources(residuals: &[String], inner: &[String]) -> Vec<String> {
    let mut lines: Vec<String> = residuals
        .iter()
        .enumerate()
        .map(|(i, source)| format!("UNDERDET   eq {i} {source}"))
        .collect();
    lines.extend(
        inner
            .iter()
            .enumerate()
            .map(|(k, source)| format!("UNDERDET   inner {k} {source}")),
    );
    lines
}

/// The lines of that print: the smallest pivot of the raw and of the
/// scaled Jacobian, each unknown with its value and the largest entry
/// of its column in both, and each raw row by the unknowns it names.
fn underdetermined_lines(
    names: &[&str],
    v: &[f64],
    raw: &[Vec<f64>],
    scaled: &[Vec<f64>],
    t: f64,
) -> Vec<String> {
    let pivot_raw = crate::linear::smallest_pivot(&mut raw.to_vec());
    let pivot_scaled = crate::linear::smallest_pivot(&mut scaled.to_vec());
    let mut lines = vec![format!(
        "UNDERDET t={t} n={} smallest pivot raw={pivot_raw:e} scaled={pivot_scaled:e}",
        names.len()
    )];
    let column = |m: &[Vec<f64>], j: usize| m.iter().map(|row| row[j].abs()).fold(0.0f64, f64::max);
    for (j, name) in names.iter().enumerate() {
        lines.push(format!(
            "UNDERDET   col {j} {name} = {:e}  |raw col| = {:e}  |scaled col| = {:e}",
            v[j],
            column(raw, j),
            column(scaled, j)
        ));
    }
    for (i, row) in raw.iter().enumerate() {
        let entries: Vec<String> = row
            .iter()
            .enumerate()
            .filter(|(_, x)| **x != 0.0)
            .map(|(j, x)| format!("{}:{x:e}", names[j]))
            .collect();
        lines.push(format!("UNDERDET   row {i} [{}]", entries.join(", ")));
    }
    if let Some(null) = near_null_direction(scaled) {
        let mut order: Vec<usize> = (0..null.len()).collect();
        order.sort_by(|&a, &b| null[b].abs().total_cmp(&null[a].abs()));
        let named: Vec<String> = order
            .iter()
            .take(8)
            .filter(|&&j| null[j].abs() > 1e-3)
            .map(|&j| format!("{}:{:.3}", names[j], null[j]))
            .collect();
        lines.push(format!("UNDERDET   null [{}]", named.join(", ")));
    }
    lines
}

/// The direction the scaled block barely moves along: the right
/// singular vector of its smallest singular value, by inverse iteration
/// on `A^T A` shifted by a hair so that a singular block still solves.
/// Works on copies only; `None` where even the shifted system will not
/// solve.
fn near_null_direction(a: &[Vec<f64>]) -> Option<Vec<f64>> {
    let n = a.len();
    if n == 0 {
        return None;
    }
    let mut ata = vec![vec![0.0f64; n]; n];
    for row in a {
        for i in 0..n {
            for j in 0..n {
                ata[i][j] += row[i] * row[j];
            }
        }
    }
    let largest = (0..n).map(|i| ata[i][i]).fold(0.0f64, f64::max).max(1e-300);
    for (i, row) in ata.iter_mut().enumerate() {
        row[i] += 1e-12 * largest;
    }
    let mut x: Vec<f64> = (0..n).map(|i| 1.0 + (i as f64 * 0.618).fract()).collect();
    for _ in 0..8 {
        let next = crate::linear::solve_linear(&mut ata.clone(), &x)?;
        let norm = next.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !(norm.is_finite() && norm > 0.0) {
            return None;
        }
        x = next.iter().map(|v| v / norm).collect();
    }
    Some(x)
}

/// Whether a re-selection compiles the run afresh with the stop time
/// and output step of the model's annotation, as it did before, rather
/// than with the ones the caller set. Off by default; the switch
/// exists so that the two halves of a measurement come from one binary.
fn carried_stop_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_CARRIED_STOP").is_some())
}

/// Whether to refuse a stalled block without first asking whether
/// what is left of its residual is the floor of the arithmetic. Off
/// by default; the switch exists so that the two halves of a
/// measurement come from one binary.
fn loudness_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_LOUDNESS_FLOOR").is_some())
}

/// The floor of the arithmetic as it stood before a row could be
/// judged by how far its coefficients carry the rounding of its
/// unknowns, beside how loud its terms got. Off by default, for the
/// two halves of a measurement to come from one binary.
fn reach_floor_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_REACH_FLOOR").is_some())
}

/// The floor as it stood before a row could be judged by the rounding
/// the rest of its block carries into it through the solve. Off by
/// default, for the two halves of a measurement to come from one
/// binary.
fn carried_floor_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_CARRIED_FLOOR").is_some())
}

/// The loudness floor as it stood before the inner unknowns of a torn
/// block carried theirs into the rows that read them.
fn inner_loudness_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_INNER_LOUDNESS").is_some())
}

/// What a retried block's refusal says, without the list of the
/// loop's unknowns that the first refusal already gave: `singular
/// Jacobian in algebraic loop`, `the Newton direction of algebraic loop
/// does not reduce the residual`. The words before the list and the
/// first clause after it are the kind; the numbers after are the
/// retry's own and stay out, so the sentence stays readable.
fn retry_gist(said: &str) -> String {
    let Some(open) = said.find(" [\"") else {
        return said.chars().take(120).collect();
    };
    let head = &said[..open];
    let tail = said[open..]
        .find("\"]")
        .map_or("", |close| &said[open + close + 2..]);
    let clause = tail.split([':', ';', ',']).next().unwrap_or("").trim_end();
    let clause: String = clause.chars().take(80).collect();
    format!("on {head}{clause}")
}

/// Whether a converged block keeps the reason a walk left behind on a
/// trial point it stepped away from. Off by default; the switch keeps
/// both halves of a measurement in one binary.
fn stale_complaints_kept() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_KEEP_STALE_COMPLAINT").is_some())
}

/// Whether a stage refused as outside what the equations answer hands
/// an `Auto` run to the implicit solver, with the refused stage's
/// complaint forgotten on the way. The two go together as one switch,
/// since the handover alone ends the run at its start on the complaint
/// the abandoned stage left.
pub(crate) fn edge_handoff_on() -> bool {
    edge_handoff() != EdgeHandoff::Off
}

/// What `OXIDELICA_EDGE_HANDOFF` asks for. Unset, or any value but the
/// two below, is the narrow reading, the default since 2026-10-15;
/// `all` is the wide one the switch had first, and `off` is the old
/// default, no handover at all, kept so that a pair can still be
/// measured against what ran before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EdgeHandoff {
    Off,
    /// Only once the explicit solver has moved off the start: the
    /// pumps leave IF97's range on a stage of a step taken at
    /// t = 3e-4 after thirteen evaluations, while every pipe that pays
    /// for the wide reading refuses on the first stage of the first
    /// step, at the start point itself, where the implicit solver then
    /// grinds for minutes - 187 s to win `SeriesPipes2`, 323 s to lose
    /// `BranchingPipes4`, 2443 s to lose `SeriesPipes1` (m410).
    AfterAStep,
    /// Wherever the refusal comes, the start point included.
    Always,
}

impl EdgeHandoff {
    fn read(said: Option<&str>) -> Self {
        match said {
            Some("off") => EdgeHandoff::Off,
            Some("all") => EdgeHandoff::Always,
            None | Some(_) => EdgeHandoff::AfterAStep,
        }
    }

    /// Whether an `Outside` refusal is handed over, `moved` saying the
    /// explicit solver has accepted a step of this segment.
    pub(crate) fn takes(self, moved: bool) -> bool {
        match self {
            EdgeHandoff::Off => false,
            EdgeHandoff::AfterAStep => moved,
            EdgeHandoff::Always => true,
        }
    }
}

pub(crate) fn edge_handoff() -> EdgeHandoff {
    static SAID: std::sync::OnceLock<EdgeHandoff> = std::sync::OnceLock::new();
    *SAID.get_or_init(|| EdgeHandoff::read(std::env::var("OXIDELICA_EDGE_HANDOFF").ok().as_deref()))
}

/// What is known of a run that crept, see the watch in `dopri.rs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CreepHandoff {
    /// It has not crept so far.
    #[default]
    Undecided,
    /// It crept, and the implicit solver has it.
    Implicit,
    /// It crept, and the implicit solver refused it.
    Refused,
}

/// Whether a run that creeps just inside the limit of stability is left
/// to the explicit solver, as it was. `OXIDELICA_NO_CREEP_HANDOFF`
/// closes the handover, so that one binary gives both numbers.
fn creep_handoff_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_CREEP_HANDOFF").is_some())
}

/// Whether a validated block leaves its last perturbed point in the
/// slots rather than the point it converged to. Off by default; the
/// switch exists so that one binary measures the repair both ways.
fn restore_validated_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_RESTORE_VALIDATED").is_some())
}

/// Whether a validated block accepted on the arithmetic floor is let
/// through without the check of determinacy a converged one is held
/// to, as it was before. Off by default; the switch exists so that the
/// two halves of a measurement come from one binary.
fn floor_determined_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_FLOOR_DETERMINED").is_some())
}

/// Whether a block accepted on the arithmetic floor *outside* a
/// validated solve is let through without the check of determinacy, as
/// it was before. Off by default; the switch exists so that the two
/// halves of a measurement come from one binary.
fn floor_doors_closed() -> bool {
    static OPEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !*OPEN.get_or_init(|| std::env::var_os("OXIDELICA_NO_FLOOR_DOORS").is_some())
}

/// Whether to take a Newton step whose direction the line search
/// could not make descend. Off by default; the switch exists so that
/// the two halves of a measurement come from one binary.
fn descent_guard_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_DESCENT_GUARD").is_some())
}

/// Whether the line search counts a row's residual whole, rounding
/// floor included, as it did before. Off by default; the switch exists
/// so that the two halves of a measurement come from one binary.
fn floor_norm_off() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NO_FLOOR_NORM").is_some())
}

/// Whether a Newton iteration is said to have returned to a point only
/// when it agrees with it to a millionth, as it was before the
/// tolerance was widened to a hundredth. Off by default; the switch
/// exists so that the two halves of a measurement come from one binary.
fn tight_circle() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_TIGHT_CIRCLE").is_some())
}

/// Whether a step the line search had to cut to a sliver counts as a
/// step. Off by default; the switch exists so that the two halves of
/// a measurement come from one binary.
fn slivers_count() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_SLIVER_STEPS").is_some())
}

/// Whether a one-unknown Newton step that turns back across a root is
/// taken whole, as it was before such a step was cut to the secant's
/// share. Off by default; the switch exists so that the two halves of
/// a measurement come from one binary.
fn no_secant_turn() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NO_SECANT_TURN").is_some())
}

/// Whether a converged block's Jacobian is divided through by its
/// columns before its rows, as it was before the order was turned
/// round. Off by default; `OXIDELICA_COLUMNS_FIRST=1` keeps both halves
/// of a measurement in one binary.
fn columns_first() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OXIDELICA_COLUMNS_FIRST").as_deref() == Ok("1"))
}

/// Whether a converged block is called underdetermined on the one
/// order of scaling alone, as it was before the second order was asked.
/// Off by default; `OXIDELICA_ONE_ORDER=1` keeps both halves of a
/// measurement in one binary.
fn one_order_only() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("OXIDELICA_ONE_ORDER").as_deref() == Ok("1"))
}

/// Whether to say, of a column the Jacobian reads as dead, which of
/// the two kinds it is: an unknown the equations never carry, or one
/// they carry at a point where the slope happens to vanish. Off by
/// default; the probe answers a question the refusal's wording cannot.
fn dead_probe() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_DEAD_PROBE").is_some())
}

/// Whether a residual moves at all when one of its unknowns is moved a
/// whole unit either way from `base`.
///
/// This is the question that separates the two kinds of dead column,
/// and it is not the question the Jacobian asked. A Jacobian entry is
/// a slope at a point; `false` here says the unknown is absent from
/// the equations, and `true` says it is present but that the point the
/// iteration stands on happens to be flat - the extremum of `m^2/2` at
/// `m = 0` being the case the library brings. Measured over the corpus
/// at 28 models refused this way, 18 of 55 dead columns were the
/// second kind.
fn column_moves_far(
    base: &[f64],
    j: usize,
    f: &[f64],
    residual: &mut impl FnMut(&[f64]) -> Vec<f64>,
) -> bool {
    let (up, down) = secant_slopes(base, j, f, residual);
    up.is_some() || down.is_some()
}

/// The slope of each equation in the unknown `j` measured over a whole
/// unit up and over a whole unit down, each `None` where the residual
/// does not move that way at all.
fn secant_slopes(
    base: &[f64],
    j: usize,
    f: &[f64],
    residual: &mut impl FnMut(&[f64]) -> Vec<f64>,
) -> (Option<Vec<f64>>, Option<Vec<f64>>) {
    let far = 1.0 + base[j].abs();
    let mut one = |d: f64| {
        let mut moved = base.to_vec();
        moved[j] = base[j] + d;
        let g = residual(&moved);
        g.iter()
            .zip(f)
            .any(|(a, b)| (a - b).abs() > 1e-12 * (1.0 + b.abs()))
            .then(|| g.iter().zip(f).map(|(a, b)| (a - b) / d).collect())
    };
    (one(far), one(-far))
}

/// The slope of each equation in the unknown `j` taken over a step of
/// a whole unit rather than over the vanishing one the Jacobian used,
/// or `None` where the block does not agree on what that slope is.
///
/// The Jacobian's column is a tangent, and a tangent at an extremum
/// says nothing: `dp = m^2/2` at `m = 0` reads as a column of zeros
/// however small the step, and the block is refused for an unknown
/// its own equations plainly carry. A secant over a unit does carry
/// it - but only where it is the same secant whichever way it was
/// walked. The square is the case that shows why: `der(x)^2 = 4` at
/// zero answers `+2` going up and `-2` going down, and a value that
/// depends on which direction was tried first is a guess dressed as
/// an answer. So both directions are asked, and the column is taken
/// only where they agree; where one side moves and the other does
/// not, the moving one is the whole of what the block says and there
/// is nothing to disagree with. Where they disagree the block has
/// more than one solution through this point and the refusal stands.
fn secant_column(
    base: &[f64],
    j: usize,
    f: &[f64],
    residual: &mut impl FnMut(&[f64]) -> Vec<f64>,
) -> Option<Vec<f64>> {
    match secant_slopes(base, j, f, residual) {
        (Some(up), Some(down)) => up
            .iter()
            .zip(&down)
            .all(|(a, b)| (a - b).abs() <= 0.25 * a.abs().max(b.abs()))
            .then_some(up),
        (Some(col), None) | (None, Some(col)) => Some(col),
        (None, None) => None,
    }
}

mod bdf;
mod dopri;
mod rk4;

/// Whether a relation turned between two readings of its indicator.
///
/// A reading of exactly zero is a relation standing on its threshold,
/// and it has turned if the next reading is off it. The product alone
/// would call that no crossing, which is how a condition turning
/// exactly on an output point - `time > 0.5` on a grid of halves - used
/// to be missed until the grid noticed it a whole step later.
pub(crate) fn turned(was: f64, now: f64) -> bool {
    was * now < 0.0 || (was == 0.0 && now != 0.0)
}

/// Whether a crossing found on the instant an event was just handled
/// keeps being placed a hair past that instant. Off by default; the
/// switch exists so that the two halves of a measurement come from one
/// binary.
fn crossing_on_handled_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_NO_CROSSING_AT_STEP_END").is_some())
}

/// Where BDF puts the event for a crossing bisected to between `lo`
/// and `hi` on the step from `t` to `t_new`, `handled_at` being the
/// instant an event was last handled.
///
/// Normally a hair past `hi`. But a bisection whose every midpoint read
/// the other sign, so that `lo` never left the step's start, has found
/// the sign already changed at that start. When the start is the instant
/// just handled, that is the residue of the algebraic solve there
/// (-1.76e-12 for a thyristor of `DC_Drive`), which the interpolant
/// re-evaluated at the same instant reads with the other sign (+8.6e-9),
/// and not a new crossing. Placed a hair past `t`, the event is handled
/// again where it already was, the step is quartered, the next try finds
/// the same, and the run walks the step down to an underflow (m330). The
/// relation has turned somewhere in the step, so the event goes to its
/// end, which is what the explicit solver already does for a reading of
/// exactly zero on the handled instant. Dropping the crossing instead
/// would leave a fired thyristor off with its voltage forward until some
/// other event came.
pub(crate) fn place_crossing(t: f64, t_new: f64, handled_at: f64, lo: f64, hi: f64) -> f64 {
    if t == handled_at && lo == t && !crossing_on_handled_off() {
        return t_new;
    }
    (hi + 1e-9 * (t_new - t)).min(t_new)
}

/// Everything a segment carries that has nothing to do with how the
/// stepping is done: the run's own bookkeeping.
///
/// Both solvers set this up the same way, walk the same grid when
/// there is nothing to integrate, and close it out the same way. Only
/// what happens between the two - explicit stages against a Newton
/// iteration - is theirs alone. Keeping the rest here is not tidiness:
/// the two copies it replaces had drifted apart twice, and each time
/// the implicit solver was the one missing a step.
pub(crate) struct Segment {
    pub(crate) values: Vec<f64>,
    pub(crate) columns: Vec<String>,
    pub(crate) rows: Vec<Vec<f64>>,
    pub(crate) y: Vec<f64>,
    pub(crate) alg_guess: Vec<f64>,
    pub(crate) scratch: Vec<f64>,
    pub(crate) state: EventState,
    pub(crate) indicators_prev: Vec<f64>,
    /// Index of the next output point on the `Interval` grid.
    pub(crate) out_i: usize,
    pub(crate) last_out_t: f64,
    pub(crate) terminated: Option<String>,
}

/// What starting a segment produced: something to integrate, or a run
/// that was over before its first step.
pub(crate) enum SegmentStart {
    Running(Box<Segment>),
    Finished(SimResult),
}

impl CompiledModel {
    /// Write one output row, and let the delays and the asserts see the
    /// point while it is evaluated.
    pub(crate) fn record_row(
        &self,
        t: f64,
        y: &[f64],
        values: &mut [f64],
        scratch: &mut Vec<f64>,
        alg_guess: &mut [f64],
        rows: &mut Vec<Vec<f64>>,
    ) -> Result<(), SimError> {
        self.eval_point(t, y, values, scratch, alg_guess)?;
        // What is written down is also what the delays remember: in
        // order, and as close together as the model asked its output to
        // be.
        self.remember_delays(t, values);
        self.check_asserts(t, values)?;
        let mut row = Vec::with_capacity(
            1 + self.states.len() + self.algebraics.len() + self.discretes.len(),
        );
        row.push(t);
        row.extend_from_slice(y);
        for &(_, slot) in &self.output_algebraics {
            row.push(values[slot]);
        }
        for &slot in &self.discrete_slots {
            row.push(values[slot]);
        }
        // A run that cannot finish writes rows at the speed it can
        // evaluate, and nothing else in the run half has a size. The
        // memory of the machine is not a ceiling anybody can plan
        // against: it is reached quietly, hours in, and takes the
        // whole measurement with it.
        let most = self.max_rows;
        if rows.len() >= most {
            return crate::err(format!(
                "`{}` wrote more than {most} output rows, the last at t = {t}: \
                 the run is producing points faster than it advances in time",
                self.name
            ));
        }
        rows.push(row);
        Ok(())
    }

    /// Set a segment up to its first output point: the initial event if
    /// this is the beginning, the resumed truth if it is not.
    ///
    /// The blocks start from the declared starts, as they always have,
    /// and only a start refused there is taken again from where the
    /// initialisation left the unknowns. Starting every run from that
    /// point instead buys `TanksWithEmptyingPipe2` and sends
    /// `Dimmer_RL` down another trajectory: a quarter more points, and
    /// at t = 1e-3 a current through the triac that no longer matches
    /// its off-conductance by 4e-9 A, where the cold start matches it
    /// to the digit. A retry changes nothing for a model that already
    /// started.
    pub(crate) fn begin_segment(&self, method: SolverMethod) -> Result<SegmentStart, SimError> {
        let cold = self.begin_segment_from(method, self.algebraic_start.clone());
        match (&cold, &self.init_guess) {
            (Err(_), Some(guess)) if std::env::var_os("OXIDELICA_NO_INIT_GUESS").is_none() => {
                self.begin_segment_from(method, guess.clone())
            }
            _ => cold,
        }
    }

    fn begin_segment_from(
        &self,
        method: SolverMethod,
        mut alg_guess: Vec<f64>,
    ) -> Result<SegmentStart, SimError> {
        // A segment begun again - the cold start refused, or the run
        // handed to the implicit solver - counts its events afresh.
        self.events_changed.set(0);
        let mut values = self.values_template.clone();
        let mut columns = vec!["time".to_string()];
        columns.extend(self.states.iter().cloned());
        columns.extend(self.output_algebraics.iter().map(|(name, _)| name.clone()));
        columns.extend(self.discretes.iter().cloned());
        let mut rows: Vec<Vec<f64>> = Vec::new();
        let mut y = self.initial.clone();
        let mut scratch = Vec::new();

        // A segment remembers its own past, from its own beginning.
        self.history.borrow_mut().iter_mut().for_each(Vec::clear);
        // And the selection monitor's reference ratios, from its first
        // check.
        self.selection_baselines.borrow_mut().clear();
        let t0 = self.start_time;
        let mut state = self.event_state();
        if self.resume {
            // Mid-run already: no initial event, and the `when`
            // conditions resume from what is true at this instant.
            self.eval_point(t0, &y, &mut values, &mut scratch, &mut alg_guess)?;
            state.when_prev = self.when_conditions(t0, &values);
        } else {
            values[self.initial_slot] = 1.0;
            // The delay's memory has to hold the starting point before
            // the initial event, which reads it while it settles.
            self.seed_delays(t0, &y, &mut values, &mut scratch, &mut alg_guess);
            // The initial event comes before the first output point: a
            // `when initial()` or a `sample(0, …)` has already fired by then.
            self.raise_time_events(t0, &mut state, &mut values);
            let start_event =
                self.handle_event(t0, &mut y, &mut values, &mut alg_guess, &mut state)?;
            if let Some(message) = start_event.terminated {
                self.record_row(t0, &y, &mut values, &mut scratch, &mut alg_guess, &mut rows)?;
                return Ok(SegmentStart::Finished(SimResult {
                    columns,
                    rows,
                    parameters: self.parameters.clone(),
                    terminated: Some(message),
                    method,
                    reselections: 0,
                    events: self.events_changed.get(),
                }));
            }
        }
        self.record_row(t0, &y, &mut values, &mut scratch, &mut alg_guess, &mut rows)?;
        self.remember_delays(t0, &values);
        let indicators_prev = self.indicator_values(t0, &values);
        // A continuation picks the grid up where it left off.
        let out_i = (t0 / self.step.max(1e-12) + 1e-9).floor() as usize + 1;
        Ok(SegmentStart::Running(Box::new(Segment {
            values,
            columns,
            rows,
            y,
            alg_guess,
            scratch,
            state,
            indicators_prev,
            out_i,
            last_out_t: t0,
            terminated: None,
        })))
    }

    /// Where the earliest relation turns between two instants, if one
    /// does.
    ///
    /// This is for the walk that has nothing to integrate. There, every
    /// value is a function of the time it is asked for, so an instant
    /// in between can simply be evaluated - where a solver would have
    /// to interpolate the step it just took. What comes back is the
    /// first instant at which the sign has changed, so the relation has
    /// definitely turned by then and the `when` watching it will see it.
    #[expect(clippy::too_many_arguments)]
    fn first_crossing(
        &self,
        from: f64,
        to: f64,
        before: &[f64],
        y: &[f64],
        values: &mut [f64],
        scratch: &mut Vec<f64>,
        alg_guess: &mut [f64],
    ) -> Result<Option<f64>, SimError> {
        if self.indicators.is_empty() || to <= from + 1e-12 {
            return Ok(None);
        }
        // A reading of exactly zero where the walk stands is a relation
        // standing on its threshold: it turns as the walk leaves, and
        // there is nothing to search for. Reading it as an indicator to
        // leave alone is what used to lose a crossing that landed on an
        // output point.
        let hair = from + (to - from) * 1e-9;
        self.eval_point(to, y, values, scratch, alg_guess)?;
        let after = self.indicator_values(to, values);
        let mut earliest: Option<f64> = None;
        for (index, (&start, &end)) in before.iter().zip(&after).enumerate() {
            if !turned(start, end) {
                continue;
            }
            if start == 0.0 {
                // A hair past the threshold is the right answer only
                // where the relation leaves zero as the walk does. An
                // indicator that is still zero a hair along has not
                // turned there at all, and stepping to the hair leaves
                // the walk in exactly the state it began in: the same
                // reading of zero, the same turn found again, another
                // hair. `Digital.Examples.FlipFlop` crept forward by
                // 1e-12 at a time from t = 0.003 and raised ten
                // thousand events without moving. What turns there is
                // a gate whose indicator holds zero over a stretch and
                // then steps off it, so the instant to stop at is
                // where it stops being zero, and that is found by
                // asking rather than assumed.
                self.eval_point(hair, y, values, scratch, alg_guess)?;
                if self.indicator_values(hair, values)[index] != 0.0 {
                    earliest = Some(earliest.map_or(hair, |so_far: f64| so_far.min(hair)));
                    continue;
                }
                let (mut lo, mut hi) = (hair, to);
                for _ in 0..40 {
                    let mid = 0.5 * (lo + hi);
                    self.eval_point(mid, y, values, scratch, alg_guess)?;
                    if self.indicator_values(mid, values)[index] == 0.0 {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                earliest = Some(earliest.map_or(hi, |so_far: f64| so_far.min(hi)));
                continue;
            }
            let (mut lo, mut hi) = (from, to);
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                self.eval_point(mid, y, values, scratch, alg_guess)?;
                if start * self.indicator_values(mid, values)[index] <= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            earliest = Some(earliest.map_or(hi, |so_far: f64| so_far.min(hi)));
        }
        Ok(earliest)
    }

    /// A model with no state to integrate: there is no step to take, so
    /// the run walks from one scheduled instant to the next output
    /// point and lets the discrete layer do the rest.
    pub(crate) fn walk_without_states(
        &self,
        segment: Segment,
        method: SolverMethod,
    ) -> Result<AdaptiveOutcome, SimError> {
        let Segment {
            mut values,
            columns,
            mut rows,
            mut y,
            mut alg_guess,
            mut scratch,
            mut state,
            mut indicators_prev,
            mut out_i,
            mut last_out_t,
            mut terminated,
            ..
        } = segment;
        let (stop, out_step) = (self.stop_time, self.step.max(1e-12));
        // The last instant this walk has been to, which is where the
        // search for a crossing starts from.
        let mut walked = last_out_t;
        loop {
            // Walk to whichever comes first: the next output point or
            // the next scheduled time event.
            let grid = out_i as f64 * out_step;
            let mut t = match state.next_time_event() {
                Some(next) if next < grid - 1e-12 => next,
                _ => grid,
            };
            if t > stop + 1e-12 {
                break;
            }
            // A relation may turn between the last instant walked to and
            // this one, and the turn is where the event belongs - not at
            // whichever grid point first happens to see it. Nothing is
            // integrated here, so every value is a function of the time
            // asked for and the crossing is found by asking, rather than
            // by interpolating a step the way the solvers do.
            if let Some(crossing) = self.first_crossing(
                walked,
                t,
                &indicators_prev,
                &y,
                &mut values,
                &mut scratch,
                &mut alg_guess,
            )? {
                t = crossing;
            }
            self.record_row(t, &y, &mut values, &mut scratch, &mut alg_guess, &mut rows)?;
            // The row just written used the model on hand; the
            // continuation writes this instant again with the one that
            // now applies.
            if !self.mode_holds(&values, t) {
                let mut outcome = self.stall_at_last_row(columns, rows, method, true)?;
                if let AdaptiveOutcome::Stalled(stall) = &mut outcome {
                    stall.partial.rows.pop();
                }
                return Ok(outcome);
            }
            if (t - grid).abs() < 1e-12 {
                last_out_t = t;
                out_i += 1;
            }
            let turned = self.raise_time_events(t, &mut state, &mut values);
            // A relation on `time` turning here can leave the mode just
            // as a crossing can; see above.
            if turned && !self.mode_holds(&values, t) {
                let mut outcome = self.stall_at_last_row(columns, rows, method, true)?;
                if let AdaptiveOutcome::Stalled(stall) = &mut outcome {
                    stall.partial.rows.pop();
                }
                return Ok(outcome);
            }
            let outcome = self.handle_event(t, &mut y, &mut values, &mut alg_guess, &mut state)?;
            if outcome.changed || turned {
                self.record_row(t, &y, &mut values, &mut scratch, &mut alg_guess, &mut rows)?;
            }
            indicators_prev = self.indicator_values(t, &values);
            walked = t;
            terminated = outcome.terminated;
            if terminated.is_some() {
                break;
            }
        }
        if terminated.is_none() {
            if last_out_t < stop - 1e-12 {
                self.record_row(
                    stop,
                    &y,
                    &mut values,
                    &mut scratch,
                    &mut alg_guess,
                    &mut rows,
                )?;
            }
            // See `finish_segment`: the end of the run is an event.
            values[self.terminal_slot] = 1.0;
            let outcome =
                self.handle_event(stop, &mut y, &mut values, &mut alg_guess, &mut state)?;
            if outcome.changed {
                self.record_row(
                    stop,
                    &y,
                    &mut values,
                    &mut scratch,
                    &mut alg_guess,
                    &mut rows,
                )?;
            }
            terminated = outcome.terminated;
        }
        Ok(AdaptiveOutcome::Finished(SimResult {
            columns,
            rows,
            parameters: self.parameters.clone(),
            terminated,
            method,
            reselections: 0,
            events: self.events_changed.get(),
        }))
    }

    /// Close a segment out: if the stepping stopped short of the stop
    /// time, that instant is still an output point and still an event.
    pub(crate) fn finish_segment(
        &self,
        segment: Segment,
        method: SolverMethod,
    ) -> Result<AdaptiveOutcome, SimError> {
        let Segment {
            mut values,
            columns,
            mut rows,
            mut y,
            mut alg_guess,
            mut scratch,
            mut state,
            last_out_t,
            mut terminated,
            ..
        } = segment;
        let stop = self.stop_time;
        if terminated.is_none() {
            if last_out_t < stop - 1e-12 {
                self.record_row(
                    stop,
                    &y,
                    &mut values,
                    &mut scratch,
                    &mut alg_guess,
                    &mut rows,
                )?;
            }
            // Reaching the stop time is itself an event: `terminal()`
            // becomes true and a `when` watching it fires once, here,
            // with everything the run arrived at still in place. A run
            // the model stopped itself never gets here, which is the
            // difference between an analysis that ended and one that
            // succeeded.
            values[self.terminal_slot] = 1.0;
            let outcome =
                self.handle_event(stop, &mut y, &mut values, &mut alg_guess, &mut state)?;
            if outcome.changed {
                self.record_row(
                    stop,
                    &y,
                    &mut values,
                    &mut scratch,
                    &mut alg_guess,
                    &mut rows,
                )?;
            }
            terminated = outcome.terminated;
        }
        Ok(AdaptiveOutcome::Finished(SimResult {
            columns,
            rows,
            parameters: self.parameters.clone(),
            terminated,
            method,
            reselections: 0,
            events: self.events_changed.get(),
        }))
    }
    /// Evaluate algebraic variables and derivatives at point (t, y).
    /// `env` is reused between calls to avoid per-step allocation.
    /// Check every `assert` at an evaluated point; a violated one stops
    /// the run with its own message and the time.
    pub(crate) fn check_asserts(&self, t: f64, values: &[f64]) -> Result<(), SimError> {
        for (condition, message, reads) in &self.asserts {
            if condition.run(values, t) == 0.0 {
                return err(format!(
                    "assertion failed at t = {t:.6}: {message}{}",
                    crate::events::values_read(reads, values)
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn eval_point(
        &self,
        t: f64,
        y: &[f64],
        values: &mut [f64],
        derivatives_out: &mut Vec<f64>,
        alg_guess: &mut [f64],
    ) -> Result<(), SimError> {
        oxidelica_parser::work::tick(oxidelica_parser::work::Step::Point);
        // Parameters sit in the array from the start and discrete values
        // are written there by the event machinery, so a point only has
        // to place the states, look up what was delayed, and run the
        // plan.
        self.fill_delays(t, values);
        for (&slot, value) in self.state_slots.iter().zip(y) {
            values[slot] = *value;
        }
        // A carried profile is read at a coordinate that is itself a
        // state, so this comes after they are in place.
        self.fill_transports(t, values);
        for stage in &self.stages {
            match stage {
                AlgStage::Explicit { var, code, .. } => {
                    values[self.algebraic_slots[*var]] = code.run(values, t);
                }
                stage @ AlgStage::Implicit { .. } => {
                    self.solve_implicit_block(t, values, stage, alg_guess, false)?;
                }
            }
        }
        derivatives_out.clear();
        for code in &self.derivatives {
            derivatives_out.push(code.run(values, t));
        }
        // A body the run walks answers with a number, so a walk that
        // failed left its reason behind rather than raising one. This is
        // where it is read back out.
        match self.walked.complaint() {
            Some(why) => {
                let said = format!("at t = {t:.6}: {why}");
                Err(why.reworded(said))
            }
            None => Ok(()),
        }
    }

    /// Solve one implicit algebraic block by damped Newton iteration
    /// with a finite-difference Jacobian. `alg_guess` supplies warm
    /// starts (the previous evaluation point) and receives the
    /// solution.
    ///
    /// The step is the full Newton one until the iteration is caught
    /// walking in a circle, and shortened to a descent from then on.
    /// The circle is what a saturating amplifier does to an undamped
    /// step: on the flat of a limiter the Jacobian says the residual
    /// can be cleared by a step landing on the opposite rail, the full
    /// step takes it, and the same argument sends the next one back.
    /// Damping from the start instead would be worse than either - a
    /// magnetic curve entering saturation raises its residual once and
    /// then converges, and a rule demanding descent every time
    /// shortens the step that was about to work.
    /// A block whose residual is not a number at the point it starts
    /// from has not diverged: it was asked a question arithmetic
    /// cannot answer, and nearly always the question is a reciprocal
    /// of an unknown standing at the zero its declaration left it.
    /// `R_m = 1/G_m` is the whole of it - nothing about the model is
    /// wrong, and the plan cannot avoid it either, because the
    /// division is written in the equation rather than in an
    /// assignment the plan chose. What is wrong is only the point the
    /// iteration was handed.
    ///
    /// So the block is tried again from off the zero rather than
    /// given up on. Which value to move to is not a free choice and
    /// no single one serves: near the pole the slope is enormous and
    /// Newton creeps, far from it the slope is flat and the Jacobian
    /// reads as singular, and the distance at which a reciprocal
    /// turns from one into the other is the model's own scale, which
    /// this layer does not know. So several are tried in turn, and
    /// the first that solves is the answer - which is then checked
    /// exactly as any other solution of the block is.
    ///
    /// A block whose residual is a number where it stands is left
    /// alone entirely: the first attempt is the start it was handed,
    /// and the rest of the list is never reached.
    pub(crate) fn solve_implicit_block(
        &self,
        t: f64,
        values: &mut [f64],
        stage: &AlgStage,
        alg_guess: &mut [f64],
        validate: bool,
    ) -> Result<(), SimError> {
        // A walk that failed on a trial point leaves its reason behind,
        // and a block that then converges has walked past it: the
        // point the reason was about is not the point handed on.
        // `TestWaterPumpDefault` took its first Newton step to a
        // pressure of -97296 Pa, `tsat` refused that pressure, the
        // step was halved back and the block converged at 142613 Pa
        // six steps later - and the run was stopped at t = 0 by the
        // refusal of the discarded step. What a block converged past
        // is dropped; what stood before the block is not its to drop,
        // and what the converged point itself raises is kept: the block
        // is asked once more from where it landed, which converges at
        // once, and whatever that asking leaves behind is the truth
        // about the answer handed on. Only a block that left a reason
        // pays for the second asking.
        let troubled_before = self.walked.troubled();
        let solved = self.solve_implicit_block_tried(t, values, stage, alg_guess, validate);
        if solved.is_ok()
            && !troubled_before
            && !stale_complaints_kept()
            && self.walked.complaint().is_some()
        {
            return self.solve_implicit_block_from(t, values, stage, alg_guess, validate, None);
        }
        solved
    }

    fn solve_implicit_block_tried(
        &self,
        t: f64,
        values: &mut [f64],
        stage: &AlgStage,
        alg_guess: &mut [f64],
        validate: bool,
    ) -> Result<(), SimError> {
        let first = self.solve_implicit_block_from(t, values, stage, alg_guess, validate, None);
        // Only the one refusal is retried, and it has to be named
        // rather than taken as "anything that failed". A block that
        // did not converge, or converged on a solution it cannot call
        // unique, has been evaluated and has something to say about
        // the model; started again from elsewhere it would say the
        // same thing more slowly, and `der(x)^2 = 4` - which has two
        // roots and must be refused - would come back with whichever
        // root the retry happened to land on. What is retried is the
        // block that was never evaluated at all.
        //
        // Following the flux tubes past the first wall, the same cure
        // was tried on a Jacobian whose column is dead at the zero the
        // block was handed - and it is not safe, which the tests said
        // at once. `der(x)^2 = 4` has a dead column at zero for the
        // same arithmetic reason, and retried from elsewhere it comes
        // back with whichever of its two roots the retry landed on: a
        // wrong number presented as a right one, in place of the
        // refusal that was owed. A dead column is a statement about
        // the block, not about the point, and it stays refused.
        // Narrowed on 22 December, on Roman's word: a column dead only
        // to the forward difference, on the seam of a switch, is a
        // statement about the side it was read from, and the Newton
        // loop reads it once more from below before refusing. A column
        // dead from both sides is still the block's, and still refused.
        let unevaluated = matches!(&first, Err(e) if e.0.contains("before any Newton step"));
        if !unevaluated || std::env::var_os("OXIDELICA_NO_ZERO_STEP").is_some() {
            return first;
        }
        let AlgStage::Implicit { torn: block, .. } = stage else {
            return first;
        };
        if !block.iter().any(|&i| alg_guess[i] == 0.0) {
            return first;
        }
        let mut met: Vec<String> = Vec::new();
        let mut last: Option<(f64, String)> = None;
        for magnitude in [1e-6, 1e-3, 1.0, 1e3] {
            let start: Vec<f64> = block
                .iter()
                .map(|&i| {
                    if alg_guess[i] == 0.0 {
                        magnitude
                    } else {
                        alg_guess[i]
                    }
                })
                .collect();
            let again =
                self.solve_implicit_block_from(t, values, stage, alg_guess, validate, Some(&start));
            match again {
                Ok(()) => return again,
                // A retry refused on the same wall - still not
                // evaluable where it starts, as a NaN parameter makes
                // every start - has nothing to add to the first words.
                Err(error) if error.0.contains("before any Newton step") => {}
                Err(error) => {
                    met.push(format!("from {magnitude} {}", retry_gist(&error.0)));
                    last = Some((magnitude, error.0));
                }
            }
        }
        // Which words lead is a question of what the census counts: it
        // reads the head of a refusal, and the head used to be the
        // first try's - a quotient at a zero start the retries had
        // already got past. Three of the four models in the census row
        // "`X` of algebraic loop" were standing at walls of their own
        // further on, counted under a wall they were not at. So where a
        // retry was evaluated, the last of them leads and the first try
        // follows. The kind of the refusal is the first's still: only
        // the words move, never what a solver does with them.
        // `OXIDELICA_FIRST_TRY_LEADS` keeps the old order.
        if let (Err(error), Some((magnitude, words))) = (&first, &last) {
            if std::env::var_os("OXIDELICA_FIRST_TRY_LEADS").is_none() {
                let earlier = &met[..met.len() - 1];
                // The gist of the first try keeps the reason a walked
                // function gave, which is the library's own sentence
                // and the one thing in the first refusal no retry says.
                let mut own = retry_gist(&error.0);
                const WALKED: &str = "before any Newton step, because ";
                if let Some(at) = error.0.find(WALKED) {
                    let reason = &error.0[at + WALKED.len() - "because ".len()..];
                    let reason = reason.split("; ").next().unwrap_or("");
                    own.push_str(", ");
                    own.push_str(reason);
                }
                let mut said = format!(
                    "{words}; this from its zero starts moved to {magnitude}, after its own \
                     start was refused {own}"
                );
                if !earlier.is_empty() {
                    said.push_str(&format!(" and it was refused {}", earlier.join(", ")));
                }
                return Err(first.unwrap_err().reworded(said));
            }
        }
        // The first refusal is the one kept, since it says what the
        // model's own start gives; but the retries were made and what
        // they met is the wall that actually stopped the block. Left
        // out, `ThreeSprings` read as a division by a zero start for a
        // shift after the retries had already got past it, onto a
        // Newton solve that would not settle.
        match first {
            Err(error) if !met.is_empty() => {
                let said = format!(
                    "{}; started again with its zero starts moved, it was refused {}",
                    error.0,
                    met.join(", ")
                );
                Err(error.reworded(said))
            }
            other => other,
        }
    }

    /// Follow a value that is not a number back through the explicit
    /// assignments that produced it, to the first quotient whose
    /// divisor came to zero.
    ///
    /// A torn block whose inner value is NaN before Newton has moved
    /// is usually not at fault: it read a value an explicit stage
    /// computed earlier, and that one read another. `FourInverters`
    /// was refused with forty NaN equations and not one of them the
    /// cause, which was `der(mn1.G.v) := mn1.icGB/mn1.cc.cGB` with a
    /// modelcard whose capacitance had come to zero. The chain is
    /// walked over the slots the stages write, at most once per stage,
    /// and answers `None` where no zero divisor stands at its end.
    /// `OXIDELICA_NO_NAN_TRACE` gives the refusal without it.
    fn trace_not_a_number(&self, slot: Slot, values: &[f64], t: f64) -> Option<String> {
        if crate::walk::switch_set("OXIDELICA_NO_NAN_TRACE") {
            return None;
        }
        let mut seen = std::collections::HashSet::new();
        let mut queue = vec![slot];
        while let Some(slot) = queue.pop() {
            if !seen.insert(slot) {
                continue;
            }
            let Some((var, source, divisors, reads)) =
                self.stages.iter().find_map(|stage| match stage {
                    AlgStage::Explicit {
                        var,
                        source,
                        divisors,
                        reads,
                        ..
                    } if self.algebraic_slots[*var] == slot => Some((var, source, divisors, reads)),
                    _ => None,
                })
            else {
                continue;
            };
            if let Some((text, _)) = divisors.iter().find(|(_, code)| code.run(values, t) == 0.0) {
                return Some(format!(
                    "`{} := {source}` divides by `{text}`, which is zero",
                    self.algebraics[*var]
                ));
            }
            queue.extend(
                reads
                    .iter()
                    .filter(|(_, read)| !values[*read].is_finite())
                    .map(|(_, read)| *read),
            );
        }
        None
    }

    /// One torn block solved by Newton from the guess it is handed, or
    /// a refusal naming what stopped it.
    ///
    /// The block's unknowns are its torn ones. Everything else in it
    /// follows explicitly from those, so an iterate becomes a residual
    /// by writing the torn values into their slots, running the inner
    /// assignments in order, and evaluating what is left. Both sides of
    /// each remaining equation are kept rather than their difference:
    /// how large a residual has to be before it means anything is a
    /// question about the numbers it was subtracted from, and both the
    /// convergence test and `on_arithmetic_floor` ask it of them.
    ///
    /// The body is a prologue of closures, one loop and an epilogue,
    /// and knowing which is which is most of finding anything in here.
    ///
    /// The prologue binds what the loop and its exits ask over and
    /// over. `residual_parts` and `residual` evaluate the block;
    /// `loudness` says how large the arithmetic behind each row got;
    /// `on_arithmetic_floor` decides whether what is left of a residual
    /// is that arithmetic rather than a distance from the solution;
    /// `start_stalled` refuses a start block re-entered too often at
    /// the same floor; `determined` builds the Jacobian again to ask
    /// whether the point the block landed on was the only one it could
    /// have landed on; and `unvalidated_door` is `determined` wearing
    /// the refusal owed where the acceptance was not validated. They
    /// are closures and not methods because each reads the same four
    /// things - the torn block, its inner assignments, its residuals
    /// and `t`.
    ///
    /// The loop is `budget` turns, sixty of them, and one turn runs in
    /// this order. The residual at the current point. The retreat where
    /// it is not a number, which halves the last step rather than
    /// calling the block diverged, and the refusal where that retreat
    /// is exhausted. The separate refusal for iteration zero, where the
    /// block never had a finite point to step from at all and
    /// [`Self::trace_not_a_number`] is asked which assignment lost it.
    /// The convergence test and the accepting exit. The
    /// finite-difference Jacobian, a column at a time, each column
    /// grown until it answers and then read again from twice as far, so
    /// that a coefficient below what the residual can resolve is told
    /// from one that is genuinely zero at this point. The linear solve,
    /// and four things tried where it comes back with nothing - the
    /// columns put in one unit, a secant column, a retreat along the
    /// last step, the loud-row ladder - each behind a key of its own.
    /// The refusal where even those return no step. The full step, and
    /// the three things that may shorten it: circling, a rescued solve,
    /// a secant turn. The damped line search. And the new point, kept
    /// with the footing it was stepped from, because a step over the
    /// edge of a domain is taken again from there rather than thrown
    /// away.
    ///
    /// The epilogue is the budget running out, which is not divergence:
    /// a block standing on the arithmetic floor is accepted there and
    /// leaves through the same two doors as a converged one, and only a
    /// block that is neither converged nor on the floor is refused as
    /// unconverged.
    fn solve_implicit_block_from(
        &self,
        t: f64,
        values: &mut [f64],
        stage: &AlgStage,
        alg_guess: &mut [f64],
        validate: bool,
        start: Option<&[f64]>,
    ) -> Result<(), SimError> {
        let AlgStage::Implicit {
            torn: block,
            inner,
            residuals,
            residual_sources,
            inner_sources,
            inner_divisors,
            inner_reads,
            residual_reads,
            ..
        } = stage
        else {
            return Ok(());
        };
        let n = block.len();
        let mut v: Vec<f64> = match start {
            Some(given) => given.to_vec(),
            None => block.iter().map(|&i| alg_guess[i]).collect(),
        };

        // Both halves of each equation are kept, not only their
        // difference: how large a residual has to be before it means
        // anything is a question about the numbers it was subtracted
        // from, and the difference alone no longer remembers them.
        // Whether the last point was lost only in an inner assignment.
        let inner_only = std::cell::Cell::new(false);
        // Whether this solve has stood on a point where every inner
        // value was a number. An edge is something stepped over, and
        // a block that starts on the far side of one has not stepped
        // anywhere: `TestValvesIncompressibleReverse` starts with a
        // temperature its walked bracket cannot answer, and read as
        // an edge there it was refused before its first step, where
        // the residuals alone walk it to a run with every value a
        // number.
        let stood = std::cell::Cell::new(false);
        let residual_parts = |values: &mut [f64], v: &[f64]| -> Vec<(f64, f64)> {
            inner_only.set(false);
            for (j, &index) in block.iter().enumerate() {
                values[self.algebraic_slots[index]] = v[j];
            }
            // Torn values fixed: the inner unknowns follow explicitly.
            let mut lost = false;
            for (var, code) in inner {
                let value = code.run(values, t);
                lost |= !value.is_finite();
                values[self.algebraic_slots[*var]] = value;
            }
            // An inner value that is not a number puts the point over
            // the edge of a domain whether or not a residual reads it:
            // the block hands every one of its unknowns on, and a
            // residual that does not happen to read the lost one would
            // otherwise call the point a solution.
            let parts: Vec<(f64, f64)> = residuals
                .iter()
                .map(|(lhs, rhs)| (lhs.run(values, t), rhs.run(values, t)))
                .collect();
            // Only an edge the residuals did not see is the inner
            // assignments' own. Where a residual is not a number too,
            // the residuals found the edge themselves and the ordinary
            // retreat, which damps the rest of the solve, is the one
            // owed: `SeriesPipes1` read every such point as an inner
            // edge, took a full step over the same edge after each
            // retreat for fifty iterations, and handed the run to the
            // implicit solver, which ground on for forty minutes to the
            // refusal it had in thirty seconds before.
            if !lost {
                stood.set(true);
            }
            if lost
                && inner_nan_edge()
                && (inner_edge_wide()
                    || (stood.get() && parts.iter().all(|(l, r)| (l - r).is_finite())))
            {
                inner_only.set(true);
                return residuals.iter().map(|_| (f64::NAN, 0.0)).collect();
            }
            parts
        };
        let residual = |values: &mut [f64], v: &[f64]| -> Vec<f64> {
            residual_parts(values, v)
                .into_iter()
                .map(|(lhs, rhs)| lhs - rhs)
                .collect()
        };
        // How loud each equation got on the way to its residual: the
        // largest magnitude any intermediate of either side reached.
        // Asked only where a solve is about to be refused - see
        // `Code::loudest_carrying` for why the two sides alone cannot say it.
        let loudness = |values: &mut [f64], v: &[f64]| -> Vec<f64> {
            for (j, &index) in block.iter().enumerate() {
                values[self.algebraic_slots[index]] = v[j];
            }
            // An inner unknown is as loud as the arithmetic that made
            // it, and a row reading it inherits that: the inner
            // assignments run in order, so each is measured with what
            // the earlier ones carried already in hand.
            let mut carried: HashMap<usize, f64> = HashMap::new();
            let carry = !inner_loudness_off();
            for (var, code) in inner {
                let slot = self.algebraic_slots[*var];
                let mut loud = 0.0f64;
                let value = if carry {
                    code.loudest_carrying(values, t, &mut loud, &|s| {
                        carried.get(&s).copied().unwrap_or(0.0)
                    })
                } else {
                    code.run(values, t)
                };
                values[slot] = value;
                if carry {
                    carried.insert(slot, loud);
                }
            }
            residuals
                .iter()
                .map(|(lhs, rhs)| {
                    let mut loud = 0.0f64;
                    let from = |s: usize| carried.get(&s).copied().unwrap_or(0.0);
                    lhs.loudest_carrying(values, t, &mut loud, &from);
                    rhs.loudest_carrying(values, t, &mut loud, &from);
                    loud
                })
                .collect()
        };
        // Whether what is left of the residual is the floor of the
        // arithmetic rather than a distance from the solution.
        //
        // The convergence test asks this from the two sides of each
        // equation, and that is enough where the cancellation is
        // between them. Where a side cancels within itself it is not:
        // `Modelica.Electrical.Analog.Examples.Rectifier` refuses on
        // a current balance whose seventh row reads lhs = 9.313e-10,
        // rhs = 0, so the floor taken from the sides is 9e-22 while
        // the residual left is one ulp of the four million amperes
        // that were added up inside the lhs to make it
        // (`/tmp/m238/rect.txt`). Asked of the loudest number the row
        // met, 9.313225746154785e-10 is exactly 2^-30 against terms
        // of 2^22 - one ulp, so a C of 1 would do and 4 is taken as
        // slack. This is asked once, where the solve is about to be
        // refused, and never on the hot path.
        //
        // Loudness is one floor and not the only one. A row can carry
        // the rounding of its unknowns further than any number it
        // adds up: a transformer core's `der(i2[k]) - der(pin[k].i)`
        // in `Rectifier6pulse` reads a primary voltage of 73 V
        // through a reciprocal inductance of 4.4e4, so one ulp of the
        // voltage moves the row by 6.3e-10 while the loudest term it
        // meets is 73 and the loudness floor is 6.5e-14. The
        // iteration stood at 2.44e-10 for three steps running, under
        // the noise measured by moving every unknown one ulp
        // (`/tmp/m375/r6.stall`). What a row carries from that
        // rounding is the sum over its unknowns of each coefficient
        // times each unknown, and a residual within one ulp of that
        // reach is as far as any step can bring it. It is asked of
        // the matrix the iteration last stood on, and only where the
        // loudness floor said no.
        let on_arithmetic_floor =
            |values: &mut [f64], v: &[f64], jac: Option<&[Vec<f64>]>| -> bool {
                if loudness_off() {
                    return false;
                }
                let f = residual(values, v);
                let loud = loudness(values, v);
                if newton_trail() {
                    eprintln!("  floor? f={f:?}\n         loud={loud:?}");
                }
                let reach = |i: usize| -> f64 {
                    match jac {
                        Some(jac) if !reach_floor_off() && jac.len() == v.len() => {
                            jac[i].iter().zip(v).map(|(a, x)| (a * x).abs()).sum()
                        }
                        _ => 0.0,
                    }
                };
                let n = v.len();
                let reach: Vec<f64> = (0..n).map(reach).collect();
                if newton_trail() {
                    eprintln!("         reach={reach:?}");
                }
                let carried = jac.filter(|j| !carried_floor_off() && j.len() == n);
                crate::linear::rows_on_floor(&f, &loud, &reach, carried)
            };
        let block_names =
            || -> Vec<&str> { block.iter().map(|&i| self.algebraics[i].as_str()).collect() };

        // An entry the initialization made into this block that ends on
        // the arithmetic floor is counted against the start's running
        // best, and a start that has stood that long without bettering
        // it is refused by name rather than asked again for as long as
        // the outer iteration has budget. Not under
        // `OXIDELICA_NO_INIT_BLOCK_SYS`, and only while the
        // initialization is the one asking. See `StartStall`.
        let start_stalled = |values: &mut [f64], v: &[f64]| -> Result<(), SimError> {
            if !crate::walk::init_block_sys() {
                return Ok(());
            }
            let mut held = self.start_stall.borrow_mut();
            let Some(table) = held.as_mut() else {
                return Ok(());
            };
            let norm = residual(values, v)
                .iter()
                .map(|x| x * x)
                .sum::<f64>()
                .sqrt();
            let entry = table.entry(block[0]).or_default();
            entry.size = block.len();
            let most = std::env::var("OXIDELICA_START_STALL_ENTRIES")
                .ok()
                .and_then(|k| k.parse().ok())
                .unwrap_or(START_STALL_ENTRIES);
            if entry.floor_entry(norm, most) {
                let (best, entries) = (entry.best.unwrap_or(f64::NAN), entry.entries);
                return err_of(
                    Refusal::Unconverged,
                    format!(
                        "start block of {} unknowns {:?} re-entered {entries} times at t = {t}, \
                         stalled at |f| = {best:e} for the last {most} entries \
                         on the arithmetic floor, not accepted",
                        block.len(),
                        block_names()
                    ),
                );
            }
            Ok(())
        };

        // A block accepted at a validated solve still has to be
        // *determined*: a singular Jacobian means the loop admits a
        // whole family of solutions, and the one we landed on is an
        // artifact of the initial guess. Asked of whatever point the
        // block is accepted at, the converged one and the arithmetic
        // floor alike.
        let determined = |values: &mut [f64], v: &[f64]| -> Result<(), SimError> {
            let f = residual(values, v);
            let mut jac = vec![vec![0.0f64; n]; n];
            for j in 0..n {
                let mut h = fd_step_scale() * (1.0 + v[j].abs());
                // A column that comes back all zeros is asked again with a
                // larger step before it is believed. The textbook step is a
                // compromise between the truncation error of a first
                // difference and the cancellation of subtracting two nearby
                // numbers, and it is the second half a switching loop walks
                // into: an ideal diode's residual carries a term of the order
                // of its off conductance, so at `d2.s` near zero a step of
                // 1e-8 moves a residual of 1.4e4 by 1e-13 - a twentieth of an
                // ulp of the number it is added to, which the subtraction
                // gives straight back as zero. The coefficient is not zero,
                // it is below what the residual can resolve at that step, and
                // the cure is to move further rather than to read the
                // rounding as a fact about the equations. Growing costs
                // nothing where the column was already alive, because the
                // loop stops at the first step that answers; a genuinely dead
                // column stays zero however far it is moved and pays three
                // extra residual evaluations to say so.
                let mut fp = {
                    let mut perturbed = v.to_vec();
                    perturbed[j] += h;
                    residual(values, &perturbed)
                };
                if !fd_growth_off() {
                    let ceiling = 1e-3 * (1.0 + v[j].abs());
                    while h < ceiling && fp.iter().zip(&f).all(|(a, b)| a == b) {
                        h *= 100.0;
                        let mut perturbed = v.to_vec();
                        perturbed[j] += h;
                        fp = residual(values, &perturbed);
                    }
                    // What a grown step answers has to be checked before it
                    // is believed, because two different things read the
                    // same at the base step. A coefficient too small for the
                    // residual to resolve is a straight line whichever
                    // distance it is measured over, so its slope comes back
                    // the same from twice as far. A coefficient that is
                    // genuinely zero *at this point* - `der(x)^2 = 4` where
                    // the iteration stands at zero, the extremum of a square
                    // - has a slope that is whatever distance was walked,
                    // and halves when the distance doubles. So the answer is
                    // kept only where the two agree: the first is a fact
                    // about the equations, the second a fact about the step,
                    // and believing the second hands back a step for a block
                    // that really does admit two solutions.
                    if h > fd_step_scale() * (1.0 + v[j].abs()) {
                        let mut farther = v.to_vec();
                        farther[j] += h * 2.0;
                        let ff = residual(values, &farther);
                        let steady = fp.iter().zip(&ff).zip(&f).all(|((near, far), base)| {
                            let a = (near - base) / h;
                            let b = (far - base) / (h * 2.0);
                            (a - b).abs() <= 0.25 * a.abs().max(b.abs())
                        });
                        if !steady {
                            fp = f.clone();
                        }
                    }
                }
                for (i, row) in jac.iter_mut().enumerate() {
                    row[j] = (fp[i] - f[i]) / h;
                }
            }
            // Judged on a matrix whose rows have each been
            // divided through by their own largest entry. The
            // spread between one equation of a block and
            // another is a matter of the units they are
            // written in, and the comparison below is against
            // the whole matrix's largest entry, so without
            // taking that spread out the test asks about the
            // units as much as about the block. A magnetic
            // circuit is where this bites: a permeance near
            // `mu_0` and a reluctance near its reciprocal are
            // in one block by construction, and read unscaled
            // every such block is called underdetermined
            // while being plainly invertible.
            let raw = jac.clone();
            if std::env::var_os("OXIDELICA_NO_ROW_SCALING").is_none() {
                // Columns as well as rows, and for the same
                // reason read along the other axis: a row's
                // scale is the unit its equation is written
                // in, and a column's is the unit its unknown
                // is measured in. Neither is a fact about
                // whether the block determines a solution, so
                // a test that notices either is asking about
                // the units. The flux tubes are where the
                // column half bites - a reluctance near 1e6
                // beside a flux near 1e-5 - and unscaled the
                // flux's column read as dead.
                //
                // Rows first, and only then the columns. A
                // column's largest entry, read before the rows
                // are, is the unit of whichever equation shouts
                // loudest in it, not the unit of the unknown.
                // An induction machine at rest is the case: one
                // row ties the air gap's voltage to the leakage
                // inductance's with coefficients near 3e3, the
                // two columns were divided by those, and every
                // other row that told the two voltages apart was
                // crushed to 3e-4 - a pivot of 7e-9 on a block
                // whose own pivot, unscaled or by rows, is 7e-6.
                // Six machines were refused as underdetermined
                // for the order of two divisions.
                if std::env::var_os("OXIDELICA_DIVISOR_BY_MENTION").is_none() {
                    crate::linear::equilibrate_both(&mut jac, columns_first());
                } else {
                    equilibrate_rows(&mut jac);
                }
            }
            // Judged against the Jacobian's own scale, not
            // against zero. The matrix here is built by finite
            // differences, and a column that cancels exactly in
            // exact arithmetic comes back as noise of order
            // 1e-8 rather than as a zero: `x = y + 1` beside
            // `y = x - 1` is the same equation twice, and its
            // Jacobian read absolutely looks invertible. What
            // makes a block underdetermined is a direction the
            // residual barely moves along *compared with the
            // rest of the block*, which is what this asks.
            let mut singular = crate::linear::reads_singular(&jac);
            // And the other order of taking the units out
            // before the block is called underdetermined
            // (`reads_underdetermined` says why). Only where
            // both halves of the scaling ran: the switches that
            // take one away ask their own question.
            if singular
                && std::env::var_os("OXIDELICA_NO_ROW_SCALING").is_none()
                && std::env::var_os("OXIDELICA_DIVISOR_BY_MENTION").is_none()
            {
                singular =
                    crate::linear::reads_underdetermined(&raw, columns_first(), one_order_only());
            }
            if singular && underdet_detail() {
                print_underdetermined(
                    &block_names(),
                    v,
                    &raw,
                    &jac,
                    t,
                    (residual_sources, inner_sources),
                );
            }
            if singular {
                return err(format!(
                    "underdetermined algebraic loop {:?} at t = {t}: the equations do not determine a unique solution",
                    block_names()
                ));
            }
            // The difference quotients above wrote each
            // perturbed point into the slots, block and inner
            // unknowns alike, and the last of them is what was
            // left standing: the converged value plus one step
            // of the quotient. A caller reading the block's
            // answer read that instead - a medium's `T` fixed
            // at 300 came back as 300.00000301, which is 300
            // plus 1e-8 of (1 + 300), and the check of the
            // declared start refused the model for it. So the
            // answer is written back before it is handed on.
            if !restore_validated_off() {
                residual(values, v);
            }
            Ok(())
        };
        // A block accepted on the arithmetic floor at a validated
        // solve is held to the same check as one that converged. The
        // floor says the residual can go no lower; it says nothing
        // about whether the point it stands at is the only one. Left
        // unasked, a block whose equations stop telling two unknowns
        // apart at the rounding of the numbers it adds up walked in by
        // that door with whatever the iteration last held: `x + y` and
        // `x + (1 + 1e-6) y` carried beside 1e7 came back as x =
        // 1.00058 where the answer is 1. The four library models that
        // used the door (both `Rectifier`s, `CCCVcharging`,
        // `CCCV_Stack`) pass the check at their floor (`/tmp/m425`).
        // This closes the door on the validated solve; the floor is
        // asked outside it too, and those doors are the next note's.
        let floor_checked = !floor_determined_off();
        // And the same question at the floor's other doors, where no
        // validation is asked for. The probe of shift 426 counted 12939
        // acceptances through them over the corpus, three of them
        // undetermined: `PolyphaseRectifier` and
        // `ThyristorBridge2mPulse_RLV` each stood once on a point where
        // a family of switch states fits the equations, took whichever
        // one the iteration last held, and ran on. That is a number
        // nobody can vouch for, so the acceptance is refused - only the
        // undetermined one - and the refusal names the model, the time,
        // the exit and the block, because a refusal that names nothing
        // is worth less than the number it replaced.
        let unvalidated_door =
            |values: &mut [f64], v: &[f64], exit: &str| -> Result<(), SimError> {
                determined(values, v).or_else(|e| {
                    // The family's words first and the culprit after, so that
                    // a census reading kinds counts one row for the family
                    // rather than one per model.
                    err(format!(
                        "a block accepted on the arithmetic floor {exit}, outside a validated \
                     solve, is not determined, in `{}` at t = {t}: {}",
                        self.name, e.0
                    ))
                })
            };

        let mut seen: Vec<Vec<f64>> = Vec::new();
        let mut damped = false;
        let mut over_edge = false;
        // How many steps in a row the line search could not make
        // descend. One such step is ordinary - `PumpAndValve` takes
        // one on its way and converges afterwards - so what the guard
        // below watches for is a run of them.
        let mut stuck = 0usize;
        // The step that brought the iteration to where it now stands:
        // where it came from, which way it went and how much of that
        // way it took. Kept so that a step over the edge of a domain
        // can be taken again, shorter, from the footing it left.
        let mut footing: Option<(Vec<f64>, Vec<f64>, f64)> = None;
        // The matrix the last step was taken on, for the floor a block
        // that runs out of iterations is judged against.
        let mut last_jac: Option<Vec<Vec<f64>>> = None;
        // The residual at the point the last step left, beside the
        // footing, so that a step back across a root can be measured
        // against the two points either side of it.
        let mut footing_f: Option<Vec<f64>> = None;
        // Sixty, not fifty: the valve loop of TanksWithEmptyingPipe2
        // swings for 28 iterations, turns quadratic at the 47th, stands
        // at |f| = 5e-7 on the 50th and settles on about the 51st. The
        // ceiling is shared by every loop; measured over the corpus it
        // cost no model and made the run half cheaper.
        let budget: usize = 60;
        for iteration in 0..budget {
            oxidelica_parser::work::tick(oxidelica_parser::work::Step::Newton);
            self.count_newton(t)?;
            let parts = residual_parts(values, &v);
            let f: Vec<f64> = parts.iter().map(|(lhs, rhs)| lhs - rhs).collect();
            if newton_trail() {
                let norm = f.iter().map(|x| x * x).sum::<f64>().sqrt();
                eprintln!("newton {iteration} t={t} |f|={norm:e} v={v:?} f={f:?}");
            }
            // A step that lands where the residual is not a number has
            // not diverged: the iteration was going the right way and
            // overshot the edge of a domain. Water is where this shows
            // - the trail of `SeriesPipes2` steps a pressure from
            // 4.97e5 to 2.08e7, where the IF97 formulation answers NaN,
            // and the block was reported as diverged on its second
            // iteration with a perfectly finite residual behind it.
            // Nothing at the point stepped from gives the edge away, so
            // the only thing to do is go back and take less of the same
            // step. Divergence is then what is left when even a step of
            // a millionth of the way still cannot be evaluated.
            if !f.iter().all(|x| x.is_finite()) {
                if let Some((from, dv, lambda)) = footing.take() {
                    let lambda = lambda / 2.0;
                    if lambda > 1e-6 {
                        oxidelica_parser::work::tick(oxidelica_parser::work::Step::Damped);
                        v = (0..n).map(|j| from[j] - lambda * dv[j]).collect();
                        footing = Some((from, dv, lambda));
                        over_edge = true;
                        // An edge only an inner assignment found is
                        // shortened back to and not held against the
                        // rest of the solve: the residuals never saw
                        // it, and `IdealMixing1` crossed one such edge
                        // once on its first step and then, damped for
                        // good, crept fifty iterations short of a root.
                        if inner_only.get() {
                            continue;
                        }
                        // A block that has once been over the edge
                        // keeps the shortened step for the rest of
                        // this solve. Without that it walks back to
                        // the same edge at the next full step and
                        // spends its whole budget going over and
                        // coming back, which is the trail the small
                        // model printed before this line was added.
                        damped = true;
                        continue;
                    }
                }
                // The retreat is out, and what happens without this
                // is that the walk goes on from a point whose
                // residual is not a number: the Jacobian below is
                // built there by finite differences, comes back with
                // whole rows of NaN, and `solve_linear` refuses it as
                // a singular matrix. That refusal names the one place
                // nothing is wrong. The matrix is NaN because the
                // point is, and the point is over the edge of a
                // domain the block walked off.
                //
                // Measured on three models of the hydraulic family,
                // each probed with `OXIDELICA_NEWTON_TRAIL` from the
                // root of the corpus: `BranchingPipes1`
                // (/tmp/m214/bp1b.txt) has four of nineteen Jacobian
                // rows NaN, `BranchingPipes12` (/tmp/m215/bp12.txt)
                // six of nineteen, `BranchingPipes14`
                // (/tmp/m215/bp14.txt) two of six. In all three the
                // rows that are not NaN are ordinary and independent,
                // so the matrix was never the fault; in all three the
                // iteration before was a step of the water
                // formulation into pressures of 1e7 and above, where
                // IF97 answers NaN.
                //
                // This is a wall named rather than a wall removed,
                // and the shift that wrote it says so: no model runs
                // that did not run before. What it buys is that the
                // next reader of the row is sent to the step that
                // left the domain instead of to the linear solver.
                if iteration > 0 && std::env::var_os("OXIDELICA_NO_NAN_EDGE").is_none() {
                    let lost: Vec<String> = f
                        .iter()
                        .enumerate()
                        .filter(|(_, x)| !x.is_finite())
                        .map(|(i, x)| {
                            residual_sources.get(i).map_or_else(
                                || format!("residual {i} = {x}"),
                                |source| format!("`{source}` = {x}"),
                            )
                        })
                        .collect();
                    return err(format!(
                        "algebraic loop {:?} stepped outside the domain of its own equations at \
                         t = {t}, on Newton iteration {iteration}, and the shortened steps back \
                         to the last finite point are exhausted: {lost:?}",
                        block_names()
                    ));
                }
            }
            // A residual that is not a number is not a step away from
            // the solution: the block never had a finite one to step
            // from. Reported as divergence it names a thing that did
            // not happen and sends the reader to the solver, when
            // what went wrong is upstream - an explicit assignment
            // whose divisor vanished in the branch the model starts
            // in. Say which residual, and say what it was.
            if iteration == 0 {
                if let Some((i, bad)) = f.iter().enumerate().find(|(_, x)| !x.is_finite()) {
                    // Which of the block's own values is not a number
                    // says where the fault entered: a residual built
                    // from finite inputs cannot come out NaN, so the
                    // first unknown that is one is the assignment to
                    // look at. Named, this refusal points at a line;
                    // unnamed, it points at the solver, which is the
                    // one place the fault is not.
                    let mut bad_names: Vec<String> = Vec::new();
                    let mut zero_divisor: Option<String> = None;
                    for (k, (var, _)) in inner.iter().enumerate() {
                        let value = values[self.algebraic_slots[*var]];
                        if !value.is_finite() {
                            if zero_divisor.is_none()
                                && !crate::walk::switch_set("OXIDELICA_NO_NAN_TRACE")
                            {
                                zero_divisor = inner_divisors.get(k).and_then(|divisors| {
                                    divisors.iter().find_map(|(text, code)| {
                                        (code.run(values, t) == 0.0).then(|| {
                                            format!(
                                                "`{} := {}` divides by `{text}`, which is zero",
                                                self.algebraics[*var],
                                                inner_sources.get(k).map_or("?", String::as_str)
                                            )
                                        })
                                    })
                                });
                                if zero_divisor.is_none() {
                                    let read: Vec<String> = inner_reads
                                        .get(k)
                                        .map(|names| {
                                            names
                                                .iter()
                                                .filter(|(_, slot)| !values[*slot].is_finite())
                                                .map(|(name, slot)| {
                                                    format!("{name} = {}", values[*slot])
                                                })
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if !read.is_empty() {
                                        let origin = inner_reads[k]
                                            .iter()
                                            .filter(|(_, slot)| !values[*slot].is_finite())
                                            .find_map(|(_, slot)| {
                                                self.trace_not_a_number(*slot, values, t)
                                            })
                                            .map_or_else(String::new, |why| {
                                                format!(", and the first of those came from {why}")
                                            });
                                        zero_divisor = Some(format!(
                                            "`{}` reads values settled before the block that \
                                             are not numbers: {read:?}{origin}",
                                            self.algebraics[*var]
                                        ));
                                    }
                                }
                            }
                            // The assignment, not only the name it
                            // wrote. A torn block recovers its inner
                            // unknowns from explicit expressions, and
                            // the one that came out NaN is the whole
                            // of the fault; the name alone sends the
                            // reader looking for an equation the plan
                            // no longer holds under that spelling.
                            match inner_sources.get(k) {
                                Some(source) => bad_names.push(format!(
                                    "{} = {source} = {value}",
                                    self.algebraics[*var]
                                )),
                                None => {
                                    bad_names.push(format!("{} = {value}", self.algebraics[*var]));
                                }
                            }
                        }
                    }
                    let entered = if bad_names.is_empty() {
                        // Nothing of the block's own is at fault, and
                        // a block with no inner assignments has
                        // nothing of its own at all. Then the fault
                        // came in from outside, through one of the
                        // names the residual reads, and every one of
                        // those was settled before the block was
                        // reached. Naming them is the difference
                        // between a refusal that points at a page of
                        // arithmetic and one that points at a value.
                        let read: Vec<String> = residual_reads
                            .get(i)
                            .map(|names| {
                                names
                                    .iter()
                                    .filter(|(_, slot)| !values[*slot].is_finite())
                                    .map(|(name, slot)| format!("{name} = {}", values[*slot]))
                                    .collect()
                            })
                            .unwrap_or_default();
                        if read.is_empty() {
                            // A silence here is indistinguishable from
                            // a check that never ran, and the negative
                            // finding then lives in the code rather
                            // than in what the instrument printed. Say
                            // the positive half: the fault is in the
                            // arithmetic itself, not in anything
                            // handed to it.
                            "; and every value the residual reads is a finite number".to_string()
                        } else {
                            let origin = residual_reads
                                .get(i)
                                .into_iter()
                                .flatten()
                                .filter(|(_, slot)| !values[*slot].is_finite())
                                .find_map(|(_, slot)| self.trace_not_a_number(*slot, values, t))
                                .map_or_else(String::new, |why| {
                                    format!(", and the first of those came from {why}")
                                });
                            format!("; it reads values that are not numbers: {read:?}{origin}")
                        }
                    } else {
                        let culprit = zero_divisor
                            .map_or_else(String::new, |why| format!("; first fault: {why}"));
                        format!("{culprit}; the block's own values are not numbers: {bad_names:?}")
                    };
                    let which = residual_sources
                        .get(i)
                        .map_or_else(|| format!("residual {i}"), |source| format!("`{source}`"));
                    // A body the run walks cannot raise: a walk that
                    // fails answers with a number that is not one and
                    // leaves its reason behind. If one of those is
                    // what made this residual NaN, the reason is the
                    // whole answer, and the block around it is the
                    // place the fault was noticed rather than the
                    // place it happened. Read it out before the
                    // refusal is written, or it is dropped when the
                    // block returns and the reader is sent to the
                    // solver for a fault in a function body.
                    // What the block itself found is kept beside the
                    // walk's reason rather than replaced by it: the
                    // walk names where the NaN was noticed, and the
                    // block's own values may name where it was made.
                    // PumpingSystem printed only the IF97 viscosity
                    // while `u := U/m` with `m` at zero, assembled one
                    // line earlier, was the cause - two shifts went on
                    // finding again what had already been found.
                    if let Some(why) = self.walked.complaint() {
                        let kind = why.1;
                        // The all-finite sentence names nothing, and
                        // beside a walk's reason it would only say that
                        // the fault is the walk's - which the reason
                        // already says.
                        let entered = if entered.starts_with("; and every value") {
                            String::new()
                        } else {
                            entered
                        };
                        return err_of(
                            kind,
                            format!(
                                "{which} of algebraic loop {:?} is {bad} at t = {t}, \
                             before any Newton step, because a function it calls \
                             could not be walked: {why}{entered}",
                                block_names()
                            ),
                        );
                    }
                    return err_of(
                        Refusal::Outside,
                        format!(
                            "{which} of algebraic loop {:?} is {bad} at t = {t}, \
                             before any Newton step: the equations cannot be evaluated \
                             at the values the block starts from{entered}",
                            block_names()
                        ),
                    );
                }
            }
            // An equation is solved when its two sides agree, and
            // what "agree" means is set by how large those sides are.
            // Judged against the unknown alone, a diode's exponential
            // is asked to cancel a current of a thousand million
            // against a volt: the two sides agree to every digit
            // double precision holds, their difference sits at 3e-7
            // because that is where the rounding of 1e9 lands, and
            // the test demands 1e-10. Newton then steps by nothing,
            // gets the same residual back, and spends its remaining
            // thirty-five iterations reproducing it - the trail in
            // /tmp/m202/trail.txt shows all thirty-five identical.
            // The second half of the test asks the question the
            // first cannot: a difference below the rounding noise of
            // the numbers it came from is not a distance from the
            // solution, it is the floor of the arithmetic, and no
            // iteration can go under it.
            let against_unknown = 1e-10 * self.block_tightness.get();
            let converged = f.iter().zip(&v).zip(&parts).all(|((fi, vi), (lhs, rhs))| {
                fi.abs() <= against_unknown * (1.0 + vi.abs())
                    || fi.abs() <= 1e-12 * (lhs.abs() + rhs.abs())
            });
            if converged {
                for (j, &index) in block.iter().enumerate() {
                    alg_guess[index] = v[j];
                }
                if validate {
                    determined(values, &v)?;
                }
                return Ok(());
            }
            // Finite-difference Jacobian of the residual.
            let mut jac = vec![vec![0.0f64; n]; n];
            // How loud each row got, for the ladder below that tells a
            // slope from the rounding. The residual is evaluated once more
            // after it so that the slots hold the point the differences
            // are taken from, not the loudness walk's leftovers.
            let loud_rows = if fd_noise_ladder_off() {
                vec![f64::INFINITY; n]
            } else {
                let loud = loudness(values, &v);
                residual(values, &v);
                loud
            };
            for j in 0..n {
                let mut h = fd_step_scale() * (1.0 + v[j].abs());
                // A column that comes back all zeros is asked again with a
                // larger step before it is believed. The textbook step is a
                // compromise between the truncation error of a first
                // difference and the cancellation of subtracting two nearby
                // numbers, and it is the second half a switching loop walks
                // into: an ideal diode's residual carries a term of the order
                // of its off conductance, so at `d2.s` near zero a step of
                // 1e-8 moves a residual of 1.4e4 by 1e-13 - a twentieth of an
                // ulp of the number it is added to, which the subtraction
                // gives straight back as zero. The coefficient is not zero,
                // it is below what the residual can resolve at that step, and
                // the cure is to move further rather than to read the
                // rounding as a fact about the equations. Growing costs
                // nothing where the column was already alive, because the
                // loop stops at the first step that answers; a genuinely dead
                // column stays zero however far it is moved and pays three
                // extra residual evaluations to say so.
                let mut fp = {
                    let mut perturbed = v.clone();
                    perturbed[j] += h;
                    residual(values, &perturbed)
                };
                if !fd_growth_off() {
                    // A column that moves its rows only by their rounding has
                    // not answered either, and is asked from further away the
                    // same as one that did not move. The star of a diode
                    // bridge grounded through a megohm is the case
                    // (`state/mini_m345/S.mo`): the star's current moves the
                    // last row by 1/R of the step, under the ulp of the diode
                    // currents it is summed with, and the base chattered
                    // through ten thousand events on the slope it read.
                    //
                    // The first step at which a row moved at all is kept,
                    // because it is what this ladder answered before it read
                    // past the rounding, and it is what a column that fails
                    // further out falls back to. Falling back past it to the
                    // textbook step sets a column the base held to exactly
                    // zero: `GearConstraint` has six columns that move by
                    // -1.4e-20 at 1e-4 and by nothing at 1e-2, and set to
                    // zero they make its first step singular
                    // (`/tmp/m346/gc/on.txt`).
                    let past_rounding = !fd_growth_past_rounding_off();
                    let moved = |fp: &[f64]| fp.iter().zip(&f).any(|(a, b)| a != b);
                    let mut first_moved: Option<(f64, Vec<f64>)> =
                        moved(&fp).then(|| (h, fp.clone()));
                    let ceiling = 1e-3 * (1.0 + v[j].abs());
                    while h < ceiling
                        && (!moved(&fp)
                            || (past_rounding && moved_only_by_rounding(&fp, &f, &loud_rows)))
                    {
                        h *= 100.0;
                        let mut perturbed = v.clone();
                        perturbed[j] += h;
                        fp = residual(values, &perturbed);
                        if first_moved.is_none() && moved(&fp) {
                            first_moved = Some((h, fp.clone()));
                        }
                    }
                    // What a grown step answers has to be checked before it
                    // is believed, because two different things read the
                    // same at the base step. A coefficient too small for the
                    // residual to resolve is a straight line whichever
                    // distance it is measured over, so its slope comes back
                    // the same from twice as far. A coefficient that is
                    // genuinely zero *at this point* - `der(x)^2 = 4` where
                    // the iteration stands at zero, the extremum of a square
                    // - has a slope that is whatever distance was walked,
                    // and halves when the distance doubles. So the answer is
                    // kept only where the two agree: the first is a fact
                    // about the equations, the second a fact about the step,
                    // and believing the second hands back a step for a block
                    // that really does admit two solutions.
                    if h > fd_step_scale() * (1.0 + v[j].abs()) {
                        let mut farther = v.clone();
                        farther[j] += h * 2.0;
                        let ff = residual(values, &farther);
                        // Read past the rounding, a row the column moves only
                        // by its rounding has no slope to agree about, and is
                        // let through; the column still has to move some row
                        // clear of it.
                        let rounding = |moved: f64, base: f64, loud: f64| {
                            (moved - base).abs()
                                <= FD_NOISE_ULPS * f64::EPSILON * loud.abs().max(base.abs())
                        };
                        let steady = if past_rounding {
                            let clear = fp
                                .iter()
                                .zip(&f)
                                .zip(&loud_rows)
                                .any(|((near, base), loud)| !rounding(*near, *base, *loud));
                            clear
                                && fp.iter().zip(&ff).zip(&f).zip(&loud_rows).all(
                                    |(((near, far), base), loud)| {
                                        let a = (near - base) / h;
                                        let b = (far - base) / (h * 2.0);
                                        (rounding(*near, *base, *loud)
                                            && rounding(*far, *base, *loud))
                                            || (a - b).abs() <= 0.25 * a.abs().max(b.abs())
                                    },
                                )
                        } else {
                            slopes_agree(&fp, &ff, &f, h)
                        };
                        if !steady {
                            fp = f.clone();
                            if past_rounding {
                                if let Some((h1, fp1)) = first_moved {
                                    let kept = h1 <= fd_step_scale() * (1.0 + v[j].abs()) || {
                                        let mut farther = v.clone();
                                        farther[j] += h1 * 2.0;
                                        let ff1 = residual(values, &farther);
                                        slopes_agree(&fp1, &ff1, &f, h1)
                                    };
                                    if kept {
                                        h = h1;
                                        fp = fp1;
                                    }
                                }
                            }
                        }
                    }
                }
                // A column that moved, but by no more than the rounding of
                // the loudest term its rows met, is asked again from further
                // away, the same way as a column that did not move at all.
                // The small tee of m321 is the case: `der(medium.h)` near 1
                // is added to energy terms of 7.4e9, whose sum is rounded to
                // about 1e-6, and the step of 1e-8 moves the unknown's part of
                // it by a hundredth of that. The slope read back is the
                // rounding, the Newton trail jumps 531, 7, -1.2, ..., 357 and
                // the block is refused for a direction that does not descend.
                // The step is grown tenfold until the difference stands clear
                // of the rounding and reads the same from twice as far; a
                // column that never does keeps the step it had. The step of
                // a column that already stood clear is not touched, which is
                // why this cannot move a block whose slopes were sound.
                // Only a column still at its textbook step: one the zero
                // ladder above has already grown is that ladder's, and a
                // second ladder on it is what took GearConstraint in m323.
                let textbook = h == fd_step_scale() * (1.0 + v[j].abs());
                if !fd_noise_ladder_off()
                    && (textbook || std::env::var_os("OXIDELICA_WIDE_NOISE_LADDER").is_some())
                    && moved_only_by_rounding(&fp, &f, &loud_rows)
                {
                    let ceiling = 1e-3 * (1.0 + v[j].abs());
                    let mut hh = h;
                    while hh * 10.0 <= ceiling {
                        hh *= 10.0;
                        let mut near = v.clone();
                        near[j] += hh;
                        let near = residual(values, &near);
                        if moved_only_by_rounding(&near, &f, &loud_rows) {
                            continue;
                        }
                        let mut far = v.clone();
                        far[j] += hh * 2.0;
                        let far = residual(values, &far);
                        if slopes_agree(&near, &far, &f, hh) {
                            h = hh;
                            fp = near;
                            break;
                        }
                    }
                }
                for (i, row) in jac.iter_mut().enumerate() {
                    row[j] = (fp[i] - f[i]) / h;
                }
            }
            // A column's entries are small because of the unit its
            // unknown is measured in, and no honest test may notice
            // that. The enthalpies of a cooling circuit are the case:
            // `PumpAndValve` hands a block whose five enthalpy columns
            // sit at 1e-24 beside a volume flow at 1e-4, because an
            // enthalpy is carried by a mass flow that is zero at rest,
            // and `solve_linear` judges its pivots against 1e-14 flat.
            // Divided each column through by its own largest entry the
            // block is plainly invertible; the step comes back in the
            // scaled unknowns and is divided back out again. The
            // argument is the one `equilibrate_columns` was written
            // for, one path over: the check that a *converged* block
            // is determined already scales, and the step that has to
            // get there did not.
            let mut rescued = false;
            let step = solve_linear(&mut jac.clone(), &f).or_else(|| {
                if std::env::var_os("OXIDELICA_NO_COLUMN_UNITS").is_some() {
                    return None;
                }
                let mut scaled = jac.clone();
                let units: Vec<f64> = (0..n)
                    .map(|j| scaled.iter().fold(0.0f64, |m, row| m.max(row[j].abs())))
                    .collect();
                crate::linear::equilibrate_columns(&mut scaled);
                let dv = solve_linear(&mut scaled, &f)?;
                let dv: Vec<f64> = (0..n).map(|j| dv[j] / units[j]).collect();
                rescued = dv.iter().all(|x| x.is_finite());
                rescued.then_some(dv)
            });
            // A column that reads dead at the point the iteration
            // stands on, and moves when its unknown moves a whole
            // unit, is not a fact about the equations - it is a fact
            // about where the iteration happens to be standing. The
            // extremum of `m^2/2` at `m = 0` is the case the library
            // brings: the tangent is flat there and nowhere else, so
            // the matrix is singular for a block that is perfectly
            // determined. A secant over that unit gives the column
            // the tangent could not, and the iteration walks off the
            // extremum by its own arithmetic.
            //
            // The whole of this lives past a step that already came
            // back as nothing, so it cannot touch a model that runs:
            // the only road here is the one that ends in a refusal,
            // and what it can do is turn that refusal into an answer.
            // A column that does not move from a unit away keeps its
            // refusal, in the same words - that one is the equations
            // speaking, and no arithmetic on the matrix answers it.
            let step = step.or_else(|| {
                if std::env::var_os("OXIDELICA_NO_SECANT_COLUMN").is_some() {
                    return None;
                }
                let flat: Vec<usize> = (0..n)
                    .filter(|&j| jac.iter().all(|row| row[j] == 0.0))
                    .collect();
                if flat.is_empty() {
                    return None;
                }
                let mut patched = jac.clone();
                for &j in &flat {
                    let col = secant_column(&v, j, &f, &mut |w| residual(values, w))?;
                    for (i, row) in patched.iter_mut().enumerate() {
                        row[j] = col[i];
                    }
                }
                let dv = solve_linear(&mut patched, &f)?;
                rescued = dv.iter().all(|x| x.is_finite());
                rescued.then_some(dv)
            });
            // A matrix that gives no step at a point the last step
            // reached is first a fact about that step, and only after
            // that a fact about the equations. A Newton step taken
            // from the extremum of a square is a huge one - the slope
            // there is nearly flat - and it lands where the residuals
            // are 1e23 and more. There a column whose unknown moves by
            // a few thousand changes nothing a double can hold, reads
            // as exactly zero from near and from far, and the block
            // was refused as not mentioning an unknown its equations
            // plainly write out. `MomentumBalanceFittings` is the
            // case the library brings: `suddenExpansion2.m_flow`
            // starts at zero, the first step walks it to 3.3e8, and
            // `p_total_a = port_a.p + 0.5*m_flow^2/...` was said not
            // to mention `p_total_a`. So the step that led here is
            // taken again, shorter, from the footing it left - the
            // same retreat as from the edge of a domain - and the
            // refusal below speaks only for the point a block starts
            // from or for a step a millionth long.
            // A block that stands on the seam of a switch - a check
            // valve at zero flow, a friction at rest - is read by the
            // forward difference on the side the step leans into, and
            // there one branch may not mention an unknown the other
            // branch does. Read once more from below, the Jacobian is
            // the other branch's, and if that one gives a step the
            // block was determined after all. On by default since 22
            // December on Roman's word (it won ThyristorBridge2mPulse_RLV
            // and cost no model); OXIDELICA_NO_BACK_DIFF=1 turns it off
            // for measuring. A step from it is taken like any.
            let step = step.or_else(|| {
                if std::env::var_os("OXIDELICA_NO_BACK_DIFF").is_some() {
                    return None;
                }
                let dv = back_difference_step(&v, &f, |below| residual(values, below))?;
                rescued = dv.iter().all(|x| x.is_finite());
                rescued.then_some(dv)
            });
            let step =
                if step.is_none() && std::env::var_os("OXIDELICA_NO_SINGULAR_RETREAT").is_none() {
                    if let Some((from, dv, lambda)) = footing.take() {
                        let lambda = lambda / 2.0;
                        if lambda > 1e-6 {
                            oxidelica_parser::work::tick(oxidelica_parser::work::Step::Damped);
                            v = (0..n).map(|j| from[j] - lambda * dv[j]).collect();
                            footing = Some((from, dv, lambda));
                            damped = true;
                            continue;
                        }
                    }
                    None
                } else {
                    step
                };
            // A column may answer clearly in one row and be lost in the
            // rounding of another. The ladders above grow a column's
            // step only where *every* row it moved stayed inside the
            // rounding, so a column that a quiet row answers cleanly
            // keeps the textbook step for the loud row as well. The
            // battery stacks are the case (`CCCV_Stack`): the heat
            // flow of a cell's sensor sits with a coefficient of one in
            // a balance whose terms reach 3.5e9 at the start, where a
            // step of 1e-8 moves nothing a double can hold, and in a
            // second row, `lossPower = Q_flow`, where it moves cleanly.
            // Read that way the sensor's column and the bus's are the
            // same column with the sign turned, and the loop was
            // refused as singular. So, past a step that has already
            // come back as nothing, each entry read as exactly zero in
            // a row loud enough that a unit slope over the step would
            // not show is asked again from further away, row by row,
            // and kept only where it stands clear of the rounding and
            // reads the same from twice the distance. A row that does
            // not carry the unknown stays zero however far it is moved.
            // `OXIDELICA_NO_LOUD_ROW_LADDER` keeps the old reading so
            // that one binary can be measured against itself.
            let step = step.or_else(|| {
                if std::env::var_os("OXIDELICA_NO_LOUD_ROW_LADDER").is_some() {
                    return None;
                }
                let mut patched = jac.clone();
                let mut changed = false;
                for j in 0..n {
                    let base = fd_step_scale() * (1.0 + v[j].abs());
                    let mut open: Vec<usize> = (0..n)
                        .filter(|&i| {
                            let floor = FD_NOISE_ULPS * f64::EPSILON * loud_rows[i].max(f[i].abs());
                            jac[i][j] == 0.0 && floor.is_finite() && base < floor
                        })
                        .collect();
                    let ceiling = 1e-3 * (1.0 + v[j].abs());
                    let mut hh = base;
                    while !open.is_empty() && hh * 10.0 <= ceiling {
                        hh *= 10.0;
                        let mut near = v.clone();
                        near[j] += hh;
                        let near = residual(values, &near);
                        let mut far = v.clone();
                        far[j] += hh * 2.0;
                        let far = residual(values, &far);
                        open.retain(|&i| {
                            let floor = FD_NOISE_ULPS * f64::EPSILON * loud_rows[i].max(f[i].abs());
                            if (near[i] - f[i]).abs() <= floor {
                                return true;
                            }
                            let a = (near[i] - f[i]) / hh;
                            let b = (far[i] - f[i]) / (hh * 2.0);
                            if (a - b).abs() <= 0.25 * a.abs().max(b.abs()) {
                                patched[i][j] = a;
                                changed = true;
                                return false;
                            }
                            true
                        });
                    }
                }
                residual(values, &v);
                if !changed {
                    return None;
                }
                let dv = solve_linear(&mut patched, &f)?;
                rescued = dv.iter().all(|x| x.is_finite());
                rescued.then_some(dv)
            });
            let Some(dv) = step else {
                // A column that is exactly zero is not a matrix that
                // happened to come out ill conditioned: it is the
                // block saying that nothing in it moves when that
                // unknown moves, so no arithmetic on the matrix can
                // find a step for it. Reported as a singular Jacobian
                // the refusal names the solver, and the solver is the
                // one place nothing is wrong - the fault is upstream,
                // where the unknown was paired with an equation whose
                // coefficient on it is zero at these values. Say
                // which unknown, and say that the equations do not
                // mention it.
                //
                // Measured on the library, /tmp/m200/census2.txt: the
                // thirty-four models that said `singular Jacobian`
                // came apart into twenty-two that say this and twelve
                // that still say the other, so two thirds of the row
                // were a dead column wearing the words of an ill
                // conditioned matrix. No model moved - a refusal
                // renamed is a wall named, not a wall removed - and
                // 868/526 stood before and after. The smallest of the
                // twenty-two are one unknown apiece and show the two
                // ways in: `T1.irc` of the Spice3 `Oscillator`, whose
                // `irc * m_collectorResist = ...` has a collector
                // resistance the model card leaves at zero, and
                // `bearingFriction.sa` of `GearType2`, which every
                // branch of the friction `if` drops where the bearing
                // is locked. A parameter that is zero and a branch
                // that does not mention it come to the same column.
                //
                // Narrowed since. A third way into this refusal was
                // no fact about the equations at all: a coefficient
                // small enough that the step could not resolve it
                // subtracted away to an exact zero, and the loops of
                // the switching devices - every ideal diode, switch
                // and thyristor - arrived here on that rounding. The
                // Jacobian above now asks a column that reads dead
                // again from further away, and keeps the answer only
                // where the slope is the same from twice the
                // distance. So what reaches this point is a column
                // that stayed zero over five orders of magnitude of
                // step, which is the fact about the equations the
                // message claims it is.
                //
                // Narrower again, and this time in the list rather
                // than in the test. A block may hold both kinds of
                // dead column at once, and the secant above fails
                // the whole step as soon as one of them is the
                // equations speaking - so the refusal came back
                // naming every zero column, including the ones the
                // secant had just shown to be perfectly alive at a
                // unit's distance. Naming a live column as unmentioned
                // is a wrong statement in a refusal, which sends the
                // reader to an unknown that is not the fault. The
                // list is therefore the columns that do not move
                // from far away, and the ones that do are left out.
                let dead: Vec<&str> = (0..n)
                    .filter(|&j| jac.iter().all(|row| row[j] == 0.0))
                    .filter(|&j| {
                        std::env::var_os("OXIDELICA_NO_SECANT_COLUMN").is_some()
                            || !column_moves_far(&v, j, &f, &mut |w| residual(values, w))
                    })
                    .map(|j| block_names()[j])
                    .collect();
                // Which of two different things a dead column is, said
                // by the residual rather than guessed from the name. A
                // column may be dead because the equations genuinely do
                // not carry the unknown - `i * R = v` with the model
                // card's `R` at zero - or because the point the
                // iteration stands on is an extremum of a term that
                // does carry it: `dp = m^2/2` at `m = 0` has a slope of
                // zero there and nowhere else. The message is the same
                // for both and the repairs are not, so the probe asks
                // the one question that separates them: move the
                // unknown a long way and see whether the residual
                // notices. Printed only when asked for, because the
                // answer costs two residual evaluations per dead
                // column.
                if dead_probe() {
                    for j in (0..n).filter(|&j| jac.iter().all(|row| row[j] == 0.0)) {
                        let moved = column_moves_far(&v, j, &f, &mut |w| residual(values, w));
                        eprintln!(
                            "dead column {}: {} at t = {t}",
                            block_names()[j],
                            if moved {
                                "flat here only"
                            } else {
                                "never mentioned"
                            }
                        );
                    }
                }
                if dead.is_empty() {
                    // A column flat at this point whose two secants
                    // disagree is neither an unknown the equations
                    // lack nor a matrix that came out badly: it is a
                    // block with a solution on either side of where
                    // the iteration stands, and `der(x)^2 = 4` at
                    // zero is the whole of the case - `+2` going up
                    // and `-2` going down. Saying `singular Jacobian`
                    // here names the solver, and the solver is the
                    // one place nothing is wrong. Say instead that
                    // the unknown has a solution each way and that
                    // the block does not say which was meant, which
                    // is the fact the model has to answer.
                    let split: Vec<&str> = (0..n)
                        .filter(|&j| jac.iter().all(|row| row[j] == 0.0))
                        .filter(|&j| {
                            std::env::var_os("OXIDELICA_NO_SECANT_COLUMN").is_none()
                                && secant_column(&v, j, &f, &mut |w| residual(values, w)).is_none()
                                && column_moves_far(&v, j, &f, &mut |w| residual(values, w))
                        })
                        .map(|j| block_names()[j])
                        .collect();
                    // Two secants that disagree are not yet two
                    // solutions. Each says where the root would be if
                    // the block were the straight line it measured, and
                    // a line drawn from the upper side is only an
                    // answer if the step it gives also lands on the
                    // upper side. Where both land on their own side the
                    // fork is real (`|m|^3 = c` from zero) and refused
                    // as before; where exactly one does, the solution
                    // near here is that one, and it is taken - choosing
                    // the only answer is not a guess, choosing between
                    // two would be; where neither does, there is no
                    // solution on either side, and saying "either side"
                    // there was a refusal naming the wrong fact.
                    // `OXIDELICA_NO_ROOT_SIDE` keeps the old reading.
                    let sides = (split.len() == 1
                        && std::env::var_os("OXIDELICA_NO_ROOT_SIDE").is_none())
                    .then(|| {
                        let j = (0..n).find(|&j| block_names()[j] == split[0])?;
                        let mut patched = jac.clone();
                        for k in (0..n).filter(|&k| k != j) {
                            if jac.iter().all(|row| row[k] == 0.0) {
                                let col = secant_column(&v, k, &f, &mut |w| residual(values, w))?;
                                for (i, row) in patched.iter_mut().enumerate() {
                                    row[k] = col[i];
                                }
                            }
                        }
                        let (up, down) = secant_slopes(&v, j, &f, &mut |w| residual(values, w));
                        let land = |col: Option<Vec<f64>>, sign: f64| {
                            let col = col?;
                            let mut m = patched.clone();
                            for (i, row) in m.iter_mut().enumerate() {
                                row[j] = col[i];
                            }
                            let dv = solve_linear(&mut m, &f)?;
                            (dv.iter().all(|x| x.is_finite()) && -dv[j] * sign > 0.0).then_some(dv)
                        };
                        Some((land(up, 1.0), land(down, -1.0)))
                    })
                    .flatten();
                    match sides {
                        Some((Some(dv), None)) | Some((None, Some(dv))) => {
                            let full: Vec<f64> = (0..n).map(|j| v[j] - dv[j]).collect();
                            v = full;
                            continue;
                        }
                        Some((None, None)) => {
                            // Same kind as the fork, so a shorter step
                            // is still tried: only the words change.
                            return err_of(
                                Refusal::EitherSide,
                                format!(
                                    "algebraic loop {:?} has no solution on either side of \
                                     {split:?} at t = {t}: the step each secant gives lands \
                                     on the other side, so neither direction reaches a root",
                                    block_names()
                                ),
                            );
                        }
                        _ => {}
                    }
                    if !split.is_empty() {
                        return err_of(
                            Refusal::EitherSide,
                            format!(
                            "algebraic loop {:?} has a solution on either side of {split:?} at \
                             t = {t}: the equations are answered both ways and do not say \
                             which was meant",
                            block_names()
                        ),
                        );
                    }
                    if newton_trail() {
                        for (i, row) in jac.iter().enumerate() {
                            eprintln!("jac row {i}: {row:?}");
                        }
                        eprintln!("names: {:?}", block_names());
                        // Which equation each row is, so that a row the
                        // matrix reads badly can be taken to `why`
                        // rather than guessed at from its position.
                        for (i, source) in residual_sources.iter().enumerate() {
                            eprintln!("row {i} is `{source}`");
                        }
                    }
                    return err_of(
                        Refusal::Singular,
                        format!(
                            "singular Jacobian in algebraic loop {:?} at t = {t}",
                            block_names()
                        ),
                    );
                }
                return err(format!(
                    "the equations of algebraic loop {:?} do not mention {dead:?} at t = {t}: \
                     nothing in the block changes when it does, so no step determines it",
                    block_names()
                ));
            };
            let full: Vec<f64> = (0..n).map(|j| v[j] - dv[j]).collect();
            // Newton's full step is right unless it walks in a circle.
            // On the flat of a limiter the Jacobian says the residual
            // can be cleared by a step onto the opposite rail; taken,
            // the same argument sends the next step back, and the
            // iteration swings between two points until the budget is
            // out. Nothing about the residual gives this away - it is
            // as large at one rail as at the other - so what is watched
            // for is the return itself.
            //
            // A return is a return to within a hundredth, not to within
            // a millionth. A swing between the two sides of a root does
            // not come back to the same point: each pass lands a little
            // closer, so the points it alternates between agree in the
            // third or fourth digit and never in the sixth, and a test
            // at 1e-6 read fifty such swings as fifty fresh steps. The
            // orifice of `TestDensity` swings its pressure between
            // 102650 and 100034 that way, the emptying pipes of the
            // batch plant their flows between zero and -89 kg/s, and a
            // signed square root solved from 1000 does it in one line.
            // Measured as a pair over the whole library from one binary
            // (`/tmp/m417/circ_on.txt`, `circ_off.txt`): 760 run at
            // 1e-6 and 763 at 1e-2, with no model lost.
            // `OXIDELICA_TIGHT_CIRCLE` keeps the old tolerance so that one
            // binary gives both halves of a measurement.
            let return_within = if tight_circle() { 1e-6 } else { 1e-2 };
            let circling = seen.iter().any(|old: &Vec<f64>| {
                old.iter()
                    .zip(&full)
                    .all(|(a, b)| (a - b).abs() <= return_within * (1.0 + a.abs()))
            });
            seen.push(v.clone());
            if seen.len() > 4 {
                seen.remove(0);
            }
            // Once a block has walked in a circle, every later step of
            // this solve is shortened until the residual falls. Before
            // that it is not: insisting on descent from the start
            // shortens steps that were about to work, and a magnetic
            // curve entering saturation rises once before it converges.
            //
            // A step that only exists because the columns were put in
            // their own units is shortened from its first use, and for
            // the same reason read the other way round: the pivot that
            // was too small to solve against unscaled says the block is
            // nearly flat along that unknown, so the full step is a
            // huge one across a direction the linear model barely
            // describes. `PumpAndValve` walks its enthalpies to 1e19
            // on the first such step and never comes back; shortened
            // until the residual falls, it runs.
            // A step of one unknown that turns back across the root it
            // has just jumped over, and is not much shorter than the
            // jump, is an overshoot that is not settling. The flow
            // through a fitting goes as the square root of its pressure
            // drop, near enough, and Newton on such a law from either
            // side lands on the other side about as far out: the water
            // bends of `SeveralTestCases` swing `dp` 1000, -804, 782,
            // -628 ... shrinking by a quarter a step, and a resistance
            // of the same model swings about 2.5e-10 the same way, so
            // fifty iterations end where a hundred and fifty would
            // have converged. Nothing returns, so the circle test does
            // not see it, and every swing descends a little, so the
            // line search does not either (the shrunk model and its
            // trail are `state/m483/small/B1.mo`, `/tmp/m484/W_on.txt`).
            // With the root bracketed by the last two points, the
            // secant between them is a better step than Newton's, and
            // that share of the Newton step is where the line search
            // starts. `OXIDELICA_NO_SECANT_TURN` takes the whole step.
            let mut turn: Option<f64> = None;
            if n == 1 && !no_secant_turn() {
                if let (Some((from, last, _)), Some(f0)) = (&footing, &footing_f) {
                    let (x0, f0, x1, f1) = (from[0], f0[0], v[0], f[0]);
                    if f0 * f1 < 0.0 && last[0] * dv[0] < 0.0 && dv[0].abs() > 0.25 * last[0].abs()
                    {
                        let share = f1 * (x1 - x0) / (f1 - f0) / dv[0];
                        turn = Some(if share > 0.0 && share <= 1.0 {
                            share
                        } else {
                            0.5
                        });
                    }
                }
            }
            damped |= circling || rescued || turn.is_some();
            let mut next = full;
            let mut taken = 1.0f64;
            if damped {
                // What a row holds below the rounding its unknowns carry
                // into it is not a distance any step can shorten, and a
                // norm that counts it is ruled by noise. `CCCV_Stack`
                // stands at t = 570 with one row at 1.7e-9 against a
                // reach of 3.4e7 - on its floor - and every full step
                // that would settle the row beside it is cut to 1/128
                // because the noise of the first went up.
                let floors: Vec<f64> = if floor_norm_off() {
                    vec![0.0; n]
                } else {
                    jac.iter()
                        .map(|row| {
                            f64::EPSILON
                                * row.iter().zip(&v).map(|(a, x)| (a * x).abs()).sum::<f64>()
                        })
                        .collect()
                };
                // `max` drops a NaN, so it is kept by hand: a residual
                // that is not a number has not descended.
                let norm = |r: &[f64]| {
                    r.iter()
                        .zip(&floors)
                        .map(|(x, floor)| {
                            let over = x.abs() - floor;
                            if over.is_nan() {
                                over
                            } else {
                                over.max(0.0).powi(2)
                            }
                        })
                        .sum::<f64>()
                        .sqrt()
                };
                let before = norm(&f);
                let mut lambda = 1.0f64;
                if let Some(share) = turn {
                    lambda = share;
                    next = (0..n).map(|j| v[j] - lambda * dv[j]).collect();
                }
                let mut descended = false;
                for _ in 0..20 {
                    if next.iter().all(|value| value.is_finite())
                        && norm(&residual(values, &next)) < before
                    {
                        descended = true;
                        break;
                    }
                    lambda /= 2.0;
                    oxidelica_parser::work::tick(oxidelica_parser::work::Step::Damped);
                    next = (0..n).map(|j| v[j] - lambda * dv[j]).collect();
                }
                // Twenty halvings that never brought the residual down
                // say the direction is not one the residual falls
                // along, and a millionth of such a step is no better
                // than the whole of it. Taken anyway - which is what
                // happened before this - the iteration walks uphill by
                // a millionth a time until the arithmetic hands back a
                // value that is not a number, and the Jacobian built
                // at that point is reported as singular. That refusal
                // names the matrix, and the matrix is not what is
                // wrong: `BranchingPipes2` crawls twelve iterations
                // with its residual rising from 1.6249e6 to 1.6251e6
                // and then goes NaN (/tmp/m213/bp2.txt), and every
                // column of the Jacobian printed there is NaN rather
                // than dependent. Say the thing that was measured.
                // A fall the line search could buy only by cutting the
                // step to a sliver is not a step the block can travel
                // on, and the guard as first written could not see it:
                // `descended` says a smaller residual was found and
                // says nothing about what was paid for it. Measured on
                // `BranchingPipes1` (/tmp/m214/bp1b.txt), thirteen
                // steps running come back descended with the fraction
                // shrinking from 6.25e-2 to 9.5e-7, the residual
                // falling from 1.06078e6 to 1.06076e6 - two parts in a
                // hundred thousand over the whole crawl - and each of
                // them resets `stuck` to zero, so the guard never
                // reaches three. The crawl then steps over the edge of
                // the water formulation, the residual is NaN, and the
                // Jacobian built there has four rows of NaN and is
                // reported as a singular matrix. That is the same lie
                // `BranchingPipes2` told before the guard was written,
                // wearing the one coat the guard did not look under.
                //
                // A ten thousandth of the Newton step is the line
                // between the two, and the threshold is a measurement
                // rather than a choice. A thousandth was measured and
                // cost the three `OpAmps` models and `PumpAndValve`
                // while winning `Rectifier12pulse`; a millionth traded
                // those back the other way. At a ten thousandth all
                // six run.
                // And a step that only exists because the columns were
                // put in their own units is exempt. Such a step is a
                // huge one across a direction the block is nearly flat
                // along, so the line search cutting it to a sliver is
                // the scaling being undone rather than the block
                // refusing to travel: `PumpAndValve` walks its
                // enthalpies that way and converges. Measured on the
                // named five through `--only`, the rule without this
                // exemption cost it.
                let sliver = !slivers_count() && descended && lambda < 1e-4 && !rescued;
                if (!descended || sliver) && !descent_guard_off() {
                    stuck += 1;
                    // One such step is not a verdict: `PumpAndValve`
                    // takes one on its way and converges afterwards,
                    // and a guard that fired on the first cost it.
                    // Three in a row is a block that is not going
                    // anywhere - `BranchingPipes2` has twelve.
                    if stuck >= 3 {
                        if on_arithmetic_floor(values, &v, Some(&jac)) {
                            start_stalled(values, &v)?;
                            for (j, &index) in block.iter().enumerate() {
                                alg_guess[index] = v[j];
                            }
                            if validate && floor_checked {
                                determined(values, &v)?;
                            } else if floor_doors_closed() {
                                unvalidated_door(
                                    values,
                                    &v,
                                    "after three steps that did not descend",
                                )?;
                            }
                            return Ok(());
                        }
                        // A block that went over the edge of its domain
                        // on this solve and then found no way down has
                        // been stopped by the edge rather than by the
                        // model: the pump's block, asked at the whole
                        // initialization step, steps to -4.6e5 Pa, comes
                        // back to 1.2e5 and crawls into a corner.
                        let kind = if over_edge {
                            Refusal::Outside
                        } else {
                            Refusal::Unconverged
                        };
                        // The pivot print, for a direction that buys
                        // nothing: a near-singular Jacobian is one
                        // reason a Newton step points nowhere useful.
                        if underdet_detail() {
                            print_stuck(
                                &block_names(),
                                &v,
                                &jac,
                                t,
                                (residual_sources, inner_sources),
                            );
                        }
                        return err_of(
                            kind,
                            format!(
                                "the Newton direction of algebraic loop {:?} does not reduce the \
                                 residual at t = {t}: from |f| = {before:e}, {stuck} steps running \
                                 bought a smaller residual only below {lambda:e} of the step or not \
                                 at all, so the block has no step to take from here",
                                block_names()
                            ),
                        );
                    }
                } else {
                    stuck = 0;
                }
                taken = lambda;
                if newton_trail() {
                    eprintln!("  lambda={lambda:e} descended={descended} stuck={stuck}");
                }
            }
            footing = Some((v.clone(), dv, taken));
            footing_f = Some(f.clone());
            v = next;
            if !reach_floor_off() {
                last_jac = Some(jac);
            }
            if v.iter().any(|value| !value.is_finite()) {
                return err(format!(
                    "algebraic loop diverged at t = {t}: {:?}",
                    block_names()
                ));
            }
        }
        if on_arithmetic_floor(values, &v, last_jac.as_deref()) {
            start_stalled(values, &v)?;
            for (j, &index) in block.iter().enumerate() {
                alg_guess[index] = v[j];
            }
            if validate && floor_checked {
                determined(values, &v)?;
            } else if floor_doors_closed() {
                unvalidated_door(values, &v, &format!("after {budget} iterations"))?;
            }
            return Ok(());
        }
        // The same print as for an underdetermined block, on the last
        // Jacobian the iteration stood on: a loop that will not close
        // can be near a direction it cannot move along, and the pivot
        // and that direction say whether it is. Print only.
        if underdet_detail() {
            if let Some(raw) = last_jac.as_deref() {
                print_stuck(
                    &block_names(),
                    &v,
                    raw,
                    t,
                    (residual_sources, inner_sources),
                );
            }
        }
        err_of(
            Refusal::Unconverged,
            format!(
                "algebraic loop did not converge in {budget} Newton iterations at t = {t}: {:?}",
                block_names()
            ),
        )
    }

    /// How many places in the model can raise an event, by kind:
    /// relations whose sign is watched, relations on `time`,
    /// `sample(...)` clocks, and `when` clauses. This is how a
    /// comparison of solvers picks the models where a crossing can be
    /// lost, since a relation inherited from a library block does not
    /// show in the text of the example that uses it. The relations are
    /// counted apart because they include every comparison of every
    /// function body the model inlines - a double pendulum holds tens
    /// of thousands - where the other three are what the model wrote.
    pub fn event_sources(&self) -> [usize; 4] {
        [
            self.indicators.len(),
            self.clocks.len(),
            self.samples.len(),
            self.when_clauses.len(),
        ]
    }

    /// Integrate over `[start_time, stop_time]` with the selected
    /// method, re-selecting the states and continuing whenever the
    /// current selection stalls the run.
    pub fn simulate(&self) -> Result<SimResult, SimError> {
        let mut outcome = self.run_segment_counted()?;
        let mut merged: Option<SimResult> = None;
        let mut reselections = 0usize;
        let mut mode_changes = 0usize;
        let mut last_stall = f64::NEG_INFINITY;
        loop {
            match outcome {
                AdaptiveOutcome::Finished(result) => {
                    let mut result = match merged {
                        Some(merged) => append_segment(&self.name, merged, result)?,
                        None => result,
                    };
                    result.reselections = reselections;
                    return Ok(result);
                }
                AdaptiveOutcome::Stiff | AdaptiveOutcome::Creeping => {
                    unreachable!("run_segment resolves the stiffness switch itself")
                }
                AdaptiveOutcome::Stalled(stall) => {
                    // A mode change is ordinary business - a chopper
                    // switches as often as it likes - so it is not held
                    // to the rule below. What it is held to is telling
                    // the truth: the compilation that follows must
                    // settle on a different branch, or the run would
                    // rebuild the same model at the same instant for
                    // ever.
                    if stall.mode_change {
                        if mode_changes >= 100_000 {
                            return err(format!(
                                "the model kept changing mode at t = {:.6}",
                                stall.time
                            ));
                        }
                        mode_changes += 1;
                    } else if stall.time <= last_stall + 1e-12 || reselections >= 200 {
                        // A stall that made no ground since the last one
                        // is not a wrong selection but a genuine
                        // singularity.
                        return err(format!(
                            "step size underflow at t = {:.6}: probable singularity                              (state re-selection did not help)",
                            stall.time
                        ));
                    } else {
                        last_stall = stall.time;
                        reselections += 1;
                    }
                    // Compile again at the point reached: the pivot now
                    // sees the sensitivities of this instant and picks
                    // the states that fit here.
                    let mut next = compile_at(
                        &self.flat,
                        Some(ResumePoint {
                            time: stall.time,
                            values: &stall.values,
                        }),
                        false,
                    )?;
                    next.method = self.method;
                    // As the stop time below: `simulate --tolerance` is set
                    // on the compiled model, and a compilation made afresh
                    // read the model's own again from the first event on.
                    next.tolerance = self.tolerance;
                    next.max_newton_total = self.max_newton_total;
                    next.newton_total.set(self.newton_total.get());
                    next.creep.set(self.creep.get());
                    next.max_newton_stalled = self.max_newton_stalled;
                    next.newton_stall.set(self.newton_stall.get());
                    next.max_walks_stalled = self.max_walks_stalled;
                    next.walk_stall.set(self.walk_stall.get());
                    // Where the run stops and how often it reports are
                    // the caller's to say, not the model's: `simulate
                    // --stop` and the ten steps of `library check` are
                    // both set on the compiled model after it is built.
                    // A compilation made afresh here reads them from
                    // the model's annotation again, so before this the
                    // first re-selection quietly took a ten-step check
                    // on to the model's whole stop time, and a run
                    // asked to stop at 2.5 s stopped at the default 1.0.
                    if !carried_stop_off() {
                        next.stop_time = self.stop_time;
                        next.step = self.step;
                    }
                    merged = Some(match merged {
                        Some(merged) => append_segment(&self.name, merged, stall.partial)?,
                        None => stall.partial,
                    });
                    outcome = next.run_segment_counted()?;
                }
            }
        }
    }

    /// A segment, with the most Newton work any one of its output
    /// intervals held printed afterwards where the instrument asks for
    /// it. Printed whichever way the segment ended, since the models
    /// that end in a refusal are the half the ceiling is chosen for.
    fn run_segment_counted(&self) -> Result<AdaptiveOutcome, SimError> {
        let outcome = self.run_segment();
        if std::env::var_os("OXIDELICA_NEWTON_PEAK").is_some() {
            let (held, at) = self.newton_peak.get();
            eprintln!("newton-peak {held} at t = {at} in {}", self.name);
        }
        outcome
    }

    /// Count one Newton iteration against the output interval `t`
    /// falls in, and refuse once the interval has held more than the
    /// ceiling allows.
    fn count_newton(&self, t: f64) -> Result<(), SimError> {
        let window = self.step.max(1e-12);
        let (mut start, mut held) = self.newton_window.get();
        if !matches!(
            (t - start).partial_cmp(&window),
            Some(std::cmp::Ordering::Less)
        ) {
            start = t;
            held = 0;
        }
        held += 1;
        self.newton_window.set((start, held));
        let total = self.newton_total.get() + 1;
        self.newton_total.set(total);
        if total > self.max_newton_total {
            return err(format!(
                "`{}` spent more than {} Newton iterations in the whole run, the last at t = {t}",
                self.name, self.max_newton_total
            ));
        }
        let (latest, since) = self.newton_stall.get();
        let walks = crate::walk::walks_so_far();
        let (latest, since) = if t > latest {
            self.walk_stall.set(walks);
            (t, 0)
        } else {
            (latest, since + 1)
        };
        self.newton_stall.set((latest, since));
        let walked = walks.saturating_sub(self.walk_stall.get());
        if walked > self.max_walks_stalled {
            return err(format!(
                "`{}` walked more than {} bodies without getting past t = {latest}",
                self.name, self.max_walks_stalled
            ));
        }
        if since > self.max_newton_stalled {
            return err(format!(
                "`{}` spent more than {} Newton iterations without getting past t = {latest}",
                self.name, self.max_newton_stalled
            ));
        }
        if held > self.newton_peak.get().0 {
            self.newton_peak.set((held, start));
        }
        let most = self.max_newton_one_interval;
        if held > most {
            return err(format!(
                "`{}` spent more than {most} Newton iterations between t = {start} and t = {t}, \
                 one output interval",
                self.name
            ));
        }
        Ok(())
    }

    /// A segment under the method that picks itself: explicit until
    /// stiffness says otherwise, and implicit for a run that creeps.
    ///
    /// The second is an attempt and not a verdict. The explicit solver
    /// was getting there, only slowly, so where the implicit one refuses
    /// the explicit run is taken from the start of the segment again,
    /// this time to its end. What was learned is carried to the segments
    /// after this one, which would otherwise creep through a window of
    /// their own to learn it again.
    fn run_auto(&self) -> Result<AdaptiveOutcome, SimError> {
        if self.creep.get() == CreepHandoff::Undecided {
            match self.adaptive(true, !creep_handoff_off())? {
                AdaptiveOutcome::Stiff => return self.run_stiff(),
                AdaptiveOutcome::Creeping => self.creep.set(CreepHandoff::Implicit),
                outcome => return Ok(outcome),
            }
        }
        if self.creep.get() == CreepHandoff::Implicit {
            self.walked.clear_for_handoff(true);
            if let Ok(outcome) = self.run_bdf() {
                return Ok(outcome);
            }
            self.creep.set(CreepHandoff::Refused);
            self.walked.clear_for_handoff(true);
        }
        match self.adaptive(true, false)? {
            AdaptiveOutcome::Stiff => self.run_stiff(),
            outcome => Ok(outcome),
        }
    }

    /// The implicit run of a segment the explicit solver gave up as stiff.
    fn run_stiff(&self) -> Result<AdaptiveOutcome, SimError> {
        self.walked.clear_for_handoff(edge_handoff_on());
        self.run_bdf()
    }

    /// One integration attempt with the selected method; a stall comes
    /// back to `simulate` for a re-selection.
    ///
    /// With `Auto` the explicit solver goes first and watches the
    /// product of the step size and the dominant eigenvalue of the
    /// Jacobian, which it gets for free from two stages it has already
    /// evaluated. A step size held down by stability rather than by
    /// accuracy is what "stiff" means, and once that is clear the run
    /// starts again with the implicit solver.
    pub(crate) fn run_segment(&self) -> Result<AdaptiveOutcome, SimError> {
        match self.method {
            SolverMethod::Auto => self.run_auto(),
            SolverMethod::Dopri45 => match self.adaptive(false, false)? {
                AdaptiveOutcome::Stiff | AdaptiveOutcome::Creeping => {
                    err("the stiffness watch fired without being asked")
                }
                outcome => Ok(outcome),
            },
            SolverMethod::Rk4 => self.simulate_rk4().map(AdaptiveOutcome::Finished),
            SolverMethod::Bdf => self.run_bdf(),
        }
    }

    /// Finite-difference Jacobian `df/dy` of the state right-hand side
    /// at `(t, y)`. Algebraic warm starts are kept on a scratch copy so
    /// probing does not disturb the accepted solution.
    pub(crate) fn jacobian(
        &self,
        t: f64,
        y: &[f64],
        f0: &[f64],
        values: &mut [f64],
        alg_guess: &[f64],
    ) -> Result<Vec<Vec<f64>>, SimError> {
        oxidelica_parser::work::tick(oxidelica_parser::work::Step::Jacobian);
        let n = y.len();
        let mut jac = vec![vec![0.0; n]; n];
        let mut probe = y.to_vec();
        let mut scratch = alg_guess.to_vec();
        let mut f = Vec::with_capacity(n);
        let mut deltas = vec![0.0f64; n];
        for group in &self.jacobian_groups {
            // Every column of a group is perturbed at once: they share
            // no row, so each difference belongs to exactly one of them.
            for &j in group {
                deltas[j] = 1e-7 * (1.0 + y[j].abs());
                probe[j] = y[j] + deltas[j];
            }
            self.eval_point(t, &probe, values, &mut f, &mut scratch)?;
            for &j in group {
                probe[j] = y[j];
                for &i in &self.jacobian_rows[j] {
                    jac[i][j] = (f[i] - f0[i]) / deltas[j];
                }
            }
        }
        Ok(jac)
    }
}

/// The Newton step from a Jacobian read by the backward difference,
/// for a block whose forward one came back singular: on the seam of a
/// switch the side below may mention an unknown the side above does
/// not. `None` where the backward Jacobian is singular as well.
fn back_difference_step(
    v: &[f64],
    f: &[f64],
    mut residual: impl FnMut(&[f64]) -> Vec<f64>,
) -> Option<Vec<f64>> {
    let n = v.len();
    let mut back = vec![vec![0.0; n]; f.len()];
    for j in 0..n {
        let h = fd_step_scale() * (1.0 + v[j].abs());
        let mut below = v.to_vec();
        below[j] -= h;
        let fm = residual(&below);
        for (i, row) in back.iter_mut().enumerate() {
            row[j] = (f[i] - fm[i]) / h;
        }
    }
    solve_linear(&mut back, f)
}

#[cfg(test)]
mod back_difference_tests {
    use super::{back_difference_step, fd_step_scale};
    use crate::linear::solve_linear;

    // After Kink3 of park/m688: a block of `V` and `s` started at s = 0
    // on a seam, where above it neither row mentions `s` and below it
    // the second row does. Read from above, the column of `s` is dead; read from
    // below it is not, and the step it gives is finite.
    fn kink(x: &[f64]) -> Vec<f64> {
        let (v, s) = (x[0], x[1]);
        let second = if s >= 0.0 { v - 0.5 } else { v - 0.5 + s };
        vec![v - 0.5, second]
    }

    #[test]
    fn a_column_dead_from_above_is_read_from_below() {
        let v = [0.0, 0.0];
        let f = kink(&v);
        let mut forward = vec![vec![0.0; 2]; 2];
        for j in 0..2 {
            let h = fd_step_scale() * (1.0 + v[j].abs());
            let mut above = v.to_vec();
            above[j] += h;
            let fp = kink(&above);
            for (i, row) in forward.iter_mut().enumerate() {
                row[j] = (fp[i] - f[i]) / h;
            }
        }
        assert_eq!(forward[1][1], 0.0);
        assert!(solve_linear(&mut forward, &f).is_none());
        let dv = back_difference_step(&v, &f, kink).expect("a step from below");
        assert!(dv.iter().all(|x| x.is_finite()), "{dv:?}");
        let after = [v[0] - dv[0], v[1] - dv[1]];
        assert!(kink(&after).iter().all(|r| r.abs() < 1e-6), "{after:?}");
    }
}

#[cfg(test)]
mod underdetermined_print_tests {
    use super::{print_stuck, stuck_lines, underdetermined_lines, underdetermined_sources};

    // The print itself writes those lines and changes nothing: the
    // Jacobian it was handed is the same after it.
    #[test]
    fn the_stuck_print_leaves_its_jacobian_alone() {
        let raw = vec![vec![2.0, 1.0], vec![1.0, 3.0]];
        print_stuck(&["a", "b"], &[1.0, 2.0], &raw, 0.5, (&[], &[]));
        assert_eq!(raw, vec![vec![2.0, 1.0], vec![1.0, 3.0]]);
    }

    // A stuck loop's print scales its Jacobian and names its rows: a
    // regular block reads a scaled pivot of one whatever its units.
    #[test]
    fn a_stuck_regular_block_reads_a_pivot_of_one() {
        let raw = vec![vec![1e6, 0.0], vec![0.0, 1e-6]];
        let lines = stuck_lines(
            &["p", "q"],
            &[0.0, 0.0],
            &raw,
            0.0,
            (&["p = 1".to_string()], &[]),
        );
        assert!(lines[0].contains("scaled=1e0"), "{}", lines[0]);
        assert!(lines.iter().any(|l| l == "UNDERDET   eq 0 p = 1"));
    }

    // Each row is named by the equation it was built from, and each
    // inner assignment after them, in their order.
    #[test]
    fn each_row_names_its_equation() {
        let lines = underdetermined_sources(&["a = b".to_string()], &["c * 2".to_string()]);
        assert_eq!(
            lines,
            vec!["UNDERDET   eq 0 a = b", "UNDERDET   inner 0 c * 2"]
        );
    }

    // A block whose second unknown appears in no equation: the print
    // has to name that column as the dead one and give the pivot as
    // zero, since telling a dead column from a small one is all the
    // print is for.
    #[test]
    fn the_dead_column_is_named_with_its_value() {
        let raw = vec![vec![2.0, 0.0], vec![4.0, 0.0]];
        let lines = underdetermined_lines(&["x", "c"], &[1.5, 0.0], &raw, &raw, 0.0);
        assert!(lines[0].contains("raw=0e0"), "{}", lines[0]);
        assert!(lines[1].contains("x = 1.5e0") && lines[1].contains("|raw col| = 4e0"));
        assert!(lines[2].contains("c = 0e0") && lines[2].contains("|raw col| = 0e0"));
        assert_eq!(lines[3], "UNDERDET   row 0 [x:2e0]");
        // The direction the block cannot pin is the dead column.
        let null = lines
            .iter()
            .find(|l| l.contains("null"))
            .expect("a null line");
        assert!(null.starts_with("UNDERDET   null [c:"), "{null}");
    }
}

#[cfg(test)]
mod dead_column_tests {
    use super::column_moves_far;

    // The two kinds of dead column, told apart by the one question
    // the Jacobian cannot ask. Both have a slope of exactly zero at
    // the point given, so neither is distinguishable from the other
    // by the matrix the solver refuses on; the difference is whether
    // the unknown is in the equations at all.
    #[test]
    fn an_absent_unknown_and_a_flat_point_are_told_apart() {
        // `i * R = v` with `R` at zero: the unknown has left the
        // residual, and no distance will bring it back.
        let mut absent = |w: &[f64]| vec![w[0] * 0.0 - 1.0];
        let f = absent(&[0.0]);
        assert!(!column_moves_far(&[0.0], 0, &f, &mut absent));

        // `dp = m^2/2` at `m = 0`: the slope is zero at that one
        // point and the unknown is plainly there, which a step of a
        // whole unit sees at once.
        let mut flat_here = |w: &[f64]| vec![0.5 * w[0] * w[0] - 2.0];
        let f = vec![-2.0];
        assert!(column_moves_far(&[0.0], 0, &f, &mut flat_here));
    }
}

#[cfg(test)]
mod crossing_tests {
    use super::place_crossing;

    // A bisection that never left the instant just handled has found
    // the residue of that event and not a new crossing. Placed a hair
    // past it, the same event is handled again on the same instant,
    // which is how `DC_Drive` walked its step down to an underflow; the
    // event goes to the step's end instead.
    #[test]
    fn a_crossing_found_on_the_handled_instant_is_not_an_event_there() {
        let (t, t_new) = (4.6e-4, 4.7e-4);
        let hi = t + (t_new - t) * 0.5f64.powi(40);
        assert_eq!(place_crossing(t, t_new, t, t, hi), t_new);
    }

    // A crossing a real distance into the step stays where it was found,
    // on the handled instant or not, and a crossing on a step's start
    // that is not the handled instant keeps its hair.
    #[test]
    fn a_crossing_inside_the_step_keeps_its_place() {
        let (t, t_new) = (1.0, 2.0);
        let hi = 1.25;
        let hair = hi + 1e-9;
        assert_eq!(place_crossing(t, t_new, t, 1.2, hi), hair);
        assert_eq!(place_crossing(t, t_new, f64::NAN, 1.2, hi), hair);
        assert_eq!(place_crossing(t, t_new, 0.5, t, t), t + 1e-9);
    }
}

#[cfg(test)]
mod edge_handoff_tests {
    use crate::{Refusal, SimError, Walked};

    use super::EdgeHandoff;

    // The narrow reading hands an edge over only once the explicit
    // solver has moved off the start; a refusal at the start point is
    // where the implicit solver was found to grind for minutes and win
    // one pipe in five. It is the default; `all` is the wide reading
    // and `off` the old default, both kept for pairs.
    #[test]
    fn the_narrow_handover_waits_for_a_step() {
        assert_eq!(EdgeHandoff::read(None), EdgeHandoff::AfterAStep);
        assert_eq!(EdgeHandoff::read(Some("off")), EdgeHandoff::Off);
        assert_eq!(EdgeHandoff::read(Some("1")), EdgeHandoff::AfterAStep);
        assert_eq!(EdgeHandoff::read(Some("all")), EdgeHandoff::Always);
        assert!(!EdgeHandoff::AfterAStep.takes(false));
        assert!(EdgeHandoff::AfterAStep.takes(true));
        assert!(EdgeHandoff::Always.takes(false));
        assert!(!EdgeHandoff::Off.takes(true));
    }

    // A stage refused as outside what the medium answers is handed to
    // the implicit solver under the switch and only there; without it
    // the explicit solver ends the run on it, as it did before. A plain
    // refusal is never handed over, switch or no switch.
    #[test]
    fn an_outside_refusal_is_handed_over_only_under_the_switch() {
        let outside = SimError("tsat called with too low pressure".into(), Refusal::Outside);
        assert!(outside.hands_to_implicit(true));
        assert!(!outside.hands_to_implicit(false));
        let plain = SimError("anything".into(), Refusal::Plain);
        assert!(!plain.hands_to_implicit(true));
        assert!(!plain.hands_to_implicit(false));
    }

    // The complaint an abandoned explicit stage left behind is not read
    // by the implicit solver's first point under the switch, and is
    // left alone without it.
    #[test]
    fn the_handover_forgets_the_abandoned_stage_complaint() {
        let walked = Walked::empty();
        let leave = || {
            *walked.trouble.lock().unwrap() = Some(SimError(
                "tsat called with too low pressure".into(),
                Refusal::Outside,
            ));
        };
        leave();
        walked.clear_for_handoff(true);
        assert!(!walked.troubled());
        leave();
        walked.clear_for_handoff(false);
        assert!(walked.troubled());
    }
}

#[cfg(test)]
mod step_floor_tests {
    use super::step_floor_reading;

    // The floor is about whether `t + h` still moves the clock, so two
    // runs of the same model asked for different horizons must give up
    // on the same step at the same instant. Read from the horizon, a
    // stop of 10 refused a step a stop of 6 took.
    // The starting step is clamped by the horizon, `min(Interval, stop)`,
    // so the pair is taken as a run takes it rather than with the
    // starting step held still.
    #[test]
    fn the_floor_does_not_depend_on_the_horizon() {
        let t = 1.983;
        let start = |stop: f64| 1e-3f64.min(stop);
        let six = step_floor_reading(true, 6.0, t, 0.0, start(6.0));
        let ten = step_floor_reading(true, 10.0, t, 0.0, start(10.0));
        assert_eq!(six, ten);
        let h = 3e-13;
        assert!(h > ten.1, "a step the clock resolves is not refused");
        assert!(t + h != t);
        let old = step_floor_reading(false, 10.0, t, 0.0, start(10.0));
        assert!(h < old.1, "the horizon's reading stalls on it");
    }

    // `NandGate` runs to 1e-7 with no `Interval`: its starting step is
    // the horizon itself. Past the first instant its floor must not
    // stand above the old one, or a model that runs today is refused.
    #[test]
    fn a_short_horizon_gets_no_higher_floor_past_the_start() {
        for stop in [1e-7, 1e-11] {
            let h_start = 1e-3f64.min(stop).max(1e-12);
            for t in [0.0, stop * 1e-5, stop * 0.01, stop * 0.5, stop] {
                let new = step_floor_reading(true, stop, t, 0.0, h_start);
                let old = step_floor_reading(false, stop, t, 0.0, h_start);
                assert!(new.0 <= old.0 && new.1 <= old.1, "stop {stop}, t {t}");
            }
        }
    }

    #[test]
    fn at_the_start_the_floor_stands_on_the_starting_step() {
        let (give_up, stall) = step_floor_reading(true, 10.0, 0.0, 0.0, 1e-3);
        assert!((give_up - 1e-17).abs() < 1e-32);
        assert_eq!(stall, 5.0 * give_up);
    }
}

/// How many entries into the start block in a row may end on the
/// arithmetic floor without improving on the best residual the start
/// has seen, before the start is refused as stalled. Not read under
/// `OXIDELICA_NO_INIT_BLOCK_SYS`; see [`StartStall`].
pub(crate) const START_STALL_ENTRIES: usize = 24;

/// The start's memory of how its implicit block has fared across the
/// entries the initialization's own Newton makes into it.
///
/// The criterion is a running minimum and not a comparison of
/// neighbours, and both of the obvious neighbourly rules were measured
/// against the heat exchanger and fail by construction
/// (/tmp/m578x/hex_trail.txt): the floor it stands on creeps in the
/// twelfth figure, 4.0538903774583206e-6 then 4.05389037746771e-6, so
/// no two entries agree to the bit; and the outer finite-difference
/// Jacobian lifts every fourth entry to 4.5e-3, so no run of
/// non-improving neighbours is longer than three. The best residual,
/// on the other hand, is reached on the fourth entry and never bettered
/// again: thirty-two of thirty-six entries leave it standing, the same
/// at any threshold from zero to 1e-3.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StartStall {
    /// The smallest residual any entry has ended on.
    pub best: Option<f64>,
    /// Entries in a row that ended on the floor without bettering it.
    pub since: usize,
    /// Every entry counted so far.
    pub entries: usize,
    /// The longest run of `since` this start reached, for the
    /// instrument that measures the ceiling against the corpus.
    pub peak: usize,
    /// How many unknowns the block solves for, printed beside the
    /// peak so that a start's stall can be read against its size.
    pub size: usize,
}

impl StartStall {
    /// The line `OXIDELICA_START_STALL_PEAK` prints for one block of
    /// `model`, named by its first unknown.
    pub(crate) fn peak_line(&self, model: &str, first: &str) -> String {
        format!(
            "start-stall-peak {} in {model} at {first} of {} unknowns after {} entries",
            self.peak, self.size, self.entries
        )
    }

    /// Record one entry that ended on the arithmetic floor at a
    /// residual of `norm`, and say whether the start has now stalled.
    /// A residual that is not a number neither improves nor resets.
    pub(crate) fn floor_entry(&mut self, norm: f64, most: usize) -> bool {
        self.entries += 1;
        match self.best {
            _ if norm.is_nan() => self.since += 1,
            Some(best) if norm >= best => self.since += 1,
            _ => {
                self.best = Some(norm);
                self.since = 0;
            }
        }
        self.peak = self.peak.max(self.since);
        self.since >= most
    }
}

#[cfg(test)]
mod start_stall_tests {
    use super::StartStall;

    // The shape of the heat exchanger's start: a floor that creeps
    // upwards in the last figures, a Jacobian column every fourth
    // entry lifting the residual, and the best never bettered.
    #[test]
    fn a_creeping_floor_with_outliers_stalls() {
        let mut s = StartStall::default();
        let mut fired = None;
        for k in 0..40 {
            let norm = if k % 4 == 0 {
                4.52e-3
            } else {
                4.053_890_377_458_32e-6 + k as f64 * 1e-17
            };
            if s.floor_entry(norm, 12) {
                fired = Some(k);
                break;
            }
        }
        // Best reached at entry 1; twelve more without bettering it.
        assert_eq!(fired, Some(13));
    }

    #[test]
    fn a_real_improvement_resets_the_count() {
        let mut s = StartStall::default();
        for _ in 0..11 {
            assert!(!s.floor_entry(1.0, 12));
        }
        assert!(!s.floor_entry(0.5, 12));
        assert_eq!(s.since, 0);
        for _ in 0..11 {
            assert!(!s.floor_entry(0.7, 12));
        }
        assert!(s.floor_entry(f64::NAN, 12));
    }

    #[test]
    fn the_peak_line_carries_the_block_size() {
        let mut s = StartStall {
            size: 7,
            ..Default::default()
        };
        for _ in 0..3 {
            s.floor_entry(1.0, 12);
        }
        assert_eq!(
            s.peak_line("Rectifier", "a.v"),
            "start-stall-peak 2 in Rectifier at a.v of 7 unknowns after 3 entries"
        );
    }
}

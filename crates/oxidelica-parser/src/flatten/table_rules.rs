//! What the standard says a table is, and how its curve is drawn.
//!
//! `Modelica.Blocks.Types.Smoothness` and `.Extrapolation` are plain
//! enumerations, and a table carries one of each: how to get from one
//! row to the next, and what to say past the last. The numbers live
//! here rather than at either place that reads them, because both
//! places read them.
//!
//! Tables of one dimension are written out in `tables` and surfaces of
//! two in `grids`, and the second is reached only through the first.
//! What the two share is exactly this: what a table is, the two
//! enumerations, and the slope each spline rule gives a point. While
//! that sat inside `tables`, `grids` reached back into it for the
//! vocabulary and `tables` forward into `grids` for the surface - a
//! pair that cannot be read, moved or replaced apart. Here it is
//! neither of theirs.
//!
//! Nothing in this file knows an expression or a model. It is the
//! numbering and the arithmetic, and each caller brings its own way of
//! asking.

/// The smoothness numbers of `Modelica.Blocks.Types.Smoothness`,
/// counted from one the way an enumeration is.
pub(super) const LINEAR_SEGMENTS: f64 = 1.0;
pub(super) const AKIMA_SPLINE: f64 = 2.0;
pub(super) const CONSTANT_SEGMENTS: f64 = 3.0;
pub(super) const FRITSCH_BUTLAND: f64 = 4.0;
pub(super) const STEFFEN: f64 = 5.0;
pub(super) const MODIFIED_AKIMA: f64 = 6.0;

/// Whether a smoothness is one of the splines: a curve drawn through
/// the points with a slope worked out at each, rather than the
/// straight lines or the levels between them.
pub(super) fn is_a_spline(smoothness: f64) -> bool {
    matches!(
        smoothness,
        AKIMA_SPLINE | FRITSCH_BUTLAND | STEFFEN | MODIFIED_AKIMA
    )
}

/// The extrapolation numbers of `Modelica.Blocks.Types.Extrapolation`.
pub(super) const HOLD_LAST_POINT: f64 = 1.0;
pub(super) const LAST_TWO_POINTS: f64 = 2.0;
pub(super) const PERIODIC: f64 = 3.0;
pub(super) const NO_EXTRAPOLATION: f64 = 4.0;

/// One table, as the model wrote it.
pub(super) struct Table {
    /// The rows, each as many numbers wide as the matrix.
    pub(super) rows: Vec<Vec<f64>>,
    /// Which column of the matrix each output reads, counted from one.
    pub(super) columns: Vec<usize>,
    pub(super) smoothness: f64,
    pub(super) extrapolation: f64,
    /// Where the first column is time: what to add to it, and the
    /// instant before which the table says nothing at all. Both are
    /// zero for a table whose first column is an ordinary abscissa.
    pub(super) shift: f64,
    pub(super) starts: f64,
}

/// The slope the Akima spline gives each point of a table.
///
/// A weighted mean of the two straight lines meeting there, the
/// weights taken from how sharply the lines beyond them turn: where
/// the neighbours bend little the near line counts for more. Akima's
/// rule needs two lines on either side, and a table has none past its
/// ends, so the missing ones are made by carrying the end lines on -
/// which is what the standard tables do.
pub(super) fn akima_slopes(
    rows: usize,
    at: &dyn Fn(usize) -> f64,
    value: &dyn Fn(usize) -> f64,
) -> Vec<f64> {
    // The straight line of each interval, with two made up at either
    // end. Index `k + 2` of this is the line from point `k` to `k + 1`.
    let line = |first: usize| -> f64 {
        let run = at(first + 1) - at(first);
        match run == 0.0 {
            true => 0.0,
            false => (value(first + 1) - value(first)) / run,
        }
    };
    let mut lines: Vec<f64> = Vec::with_capacity(rows + 3);
    lines.push(0.0);
    lines.push(0.0);
    for first in 0..rows.saturating_sub(1) {
        lines.push(line(first));
    }
    lines.push(0.0);
    lines.push(0.0);
    let inner = rows.saturating_sub(1);
    if inner >= 2 {
        // Beyond the ends, the line carried on as the two before it
        // turned: `m[-1] = 2*m[0] - m[1]`, and the same at the far end.
        lines[1] = 2.0 * lines[2] - lines[3];
        lines[0] = 2.0 * lines[1] - lines[2];
        lines[inner + 2] = 2.0 * lines[inner + 1] - lines[inner];
        lines[inner + 3] = 2.0 * lines[inner + 2] - lines[inner + 1];
    } else if inner == 1 {
        // One interval: nothing turns, so every made-up line is that
        // one line and the spline comes out straight.
        for slot in [0, 1, 3, 4] {
            lines[slot] = lines[2];
        }
    }
    (0..rows)
        .map(|k| {
            let (before, near, far, beyond) = (lines[k], lines[k + 1], lines[k + 2], lines[k + 3]);
            let (turn_near, turn_far) = ((near - before).abs(), (beyond - far).abs());
            // Both sides straight: the two lines meeting here are the
            // answer, and where they differ their mean is.
            match turn_near + turn_far == 0.0 {
                true => (near + far) / 2.0,
                false => (turn_far * near + turn_near * far) / (turn_near + turn_far),
            }
        })
        .collect()
}

/// The slopes a spline gives a run of points, by the rule asked for.
///
/// The four splines differ only in how they choose a slope at each
/// point; what is drawn between two points is the same cubic either
/// way. This is where the choice is made, so that a table and a grid
/// make it the same way.
pub(super) fn spline_slopes(
    rows: usize,
    at: &dyn Fn(usize) -> f64,
    value: &dyn Fn(usize) -> f64,
    smoothness: f64,
) -> Vec<f64> {
    match smoothness {
        FRITSCH_BUTLAND | STEFFEN => monotone_slopes(rows, at, value, smoothness),
        MODIFIED_AKIMA => modified_akima_slopes(rows, at, value),
        _ => akima_slopes(rows, at, value),
    }
}

/// The slope a monotone spline gives each point of a table.
///
/// Akima's rule draws a smooth curve but may overshoot: between two
/// points that rise, the curve is entitled to dip. Where a table
/// stands for something that only ever rises - a characteristic
/// curve, a lookup of one quantity against another - that dip is
/// wrong, and the standard tables offer two rules that cannot make
/// one.
///
/// Fritsch-Butland takes the harmonic mean of the two lines meeting
/// at a point, weighted towards the shorter interval, and nothing at
/// all where they disagree in sign - a peak or a trough of the table
/// is flat, which is what keeps each stretch going the way it went.
///
/// Steffen starts from the ordinary central difference and then pulls
/// it back to twice the smaller of the two lines, which is the most a
/// cubic can be given at a point and still not turn back on itself.
fn monotone_slopes(
    rows: usize,
    at: &dyn Fn(usize) -> f64,
    value: &dyn Fn(usize) -> f64,
    rule: f64,
) -> Vec<f64> {
    let line = |first: usize| -> f64 {
        let run = at(first + 1) - at(first);
        match run == 0.0 {
            true => 0.0,
            false => (value(first + 1) - value(first)) / run,
        }
    };
    let width = |first: usize| at(first + 1) - at(first);
    (0..rows)
        .map(|k| {
            // The ends take the line they have, which is what both
            // rules come to where there is only one.
            if rows < 2 {
                return 0.0;
            }
            if k == 0 || k == rows - 1 {
                let only = match k == 0 {
                    true => line(0),
                    false => line(rows - 2),
                };
                if rule != STEFFEN || rows < 3 {
                    return only;
                }
                // Steffen's end: the parabola through the three
                // points nearest the end, held to twice the line so
                // that the end cannot overshoot either.
                let (near, far, h1, h2) = match k == 0 {
                    true => (line(0), line(1), width(0), width(1)),
                    false => (
                        line(rows - 2),
                        line(rows - 3),
                        width(rows - 2),
                        width(rows - 3),
                    ),
                };
                let guessed = ((2.0 * h1 + h2) * near - h1 * far) / (h1 + h2);
                if guessed * near <= 0.0 {
                    return 0.0;
                }
                if (guessed).abs() > 2.0 * near.abs() {
                    return 2.0 * near;
                }
                return guessed;
            }
            let (before, after) = (line(k - 1), line(k));
            // A peak or a trough: the two lines disagree in sign, or
            // one of them is flat. Either way the point is where the
            // table turns, and a monotone curve is flat there.
            if before * after <= 0.0 {
                return 0.0;
            }
            let (h1, h2) = (width(k - 1), width(k));
            match rule == STEFFEN {
                // Steffen: the central difference, held to twice the
                // smaller line.
                true => {
                    let central = (before * h2 + after * h1) / (h1 + h2);
                    let most = 2.0 * before.abs().min(after.abs());
                    match central.abs() > most {
                        true => most * central.signum(),
                        false => central,
                    }
                }
                // Fritsch-Butland: the weighted harmonic mean, which
                // is never larger than three times the smaller line
                // and so never overshoots.
                false => {
                    let alpha = (h1 + 2.0 * h2) / (3.0 * (h1 + h2));
                    before * after / (alpha * after + (1.0 - alpha) * before)
                }
            }
        })
        .collect()
}

/// The slope the modified Akima spline gives each point.
///
/// Akima weights the two lines meeting at a point by how sharply the
/// lines beyond them turn, and where two neighbouring intervals are
/// flat those weights are nothing and the rule falls back on an
/// average that puts a kink in a straight stretch. The modification
/// adds the width of the turn to each weight, which leaves the rule
/// as it was wherever it worked and settles the flat case towards the
/// nearer line. It is what MATLAB calls `makima`.
fn modified_akima_slopes(
    rows: usize,
    at: &dyn Fn(usize) -> f64,
    value: &dyn Fn(usize) -> f64,
) -> Vec<f64> {
    let line = |first: usize| -> f64 {
        let run = at(first + 1) - at(first);
        match run == 0.0 {
            true => 0.0,
            false => (value(first + 1) - value(first)) / run,
        }
    };
    let mut lines: Vec<f64> = Vec::with_capacity(rows + 3);
    lines.push(0.0);
    lines.push(0.0);
    for first in 0..rows.saturating_sub(1) {
        lines.push(line(first));
    }
    lines.push(0.0);
    lines.push(0.0);
    let inner = rows.saturating_sub(1);
    if inner >= 2 {
        lines[1] = 2.0 * lines[2] - lines[3];
        lines[0] = 2.0 * lines[1] - lines[2];
        lines[inner + 2] = 2.0 * lines[inner + 1] - lines[inner];
        lines[inner + 3] = 2.0 * lines[inner + 2] - lines[inner + 1];
    } else if inner == 1 {
        for slot in [0, 1, 3, 4] {
            lines[slot] = lines[2];
        }
    }
    (0..rows)
        .map(|k| {
            let (before, near, far, beyond) = (lines[k], lines[k + 1], lines[k + 2], lines[k + 3]);
            let weight_near = (beyond - far).abs() + (beyond + far).abs() / 2.0;
            let weight_far = (near - before).abs() + (near + before).abs() / 2.0;
            match weight_near + weight_far == 0.0 {
                true => (near + far) / 2.0,
                false => (weight_near * near + weight_far * far) / (weight_near + weight_far),
            }
        })
        .collect()
}

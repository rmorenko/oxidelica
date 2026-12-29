//! Bodies written outside Modelica, written again here in Rust.
//!
//! `external "C" ModelicaRandom_xorshift64star(stateIn, stateOut,
//! result)` is a name and a shape - what to call, what to hand it, what
//! comes back - and says nothing about who answers. This module is one
//! of the two who may: the answers written here, compiled in and the
//! same on every machine.
//!
//! What is here is numbers in and numbers out, which is why it sits
//! where both the compiler and the run can reach it. Flattening folds a
//! call whose arguments are all settled - the standard library builds a
//! generator's first state by drawing ten numbers from a seed, and all
//! ten fold - and the run answers the rest.
//!
//! The answer is the function's outputs in the order Modelica declared
//! them, written out flat: `random` answers three numbers, the value
//! first and then the two halves of the new state.
//!
//! [`EXTERNAL.md`](../../../docs/EXTERNAL.md) says how this is meant to
//! grow, and why the sandbox that will run the rest is not this.

/// Whether a body written here folds as it did before it learned to
/// take a matrix row by row where flattening folds it, and before the
/// decomposition learned to leave a column of rounding alone.
/// `OXIDELICA_OLD_OUTSIDE_FOLD` turns both back, so that one binary
/// gives both numbers.
pub fn old_outside_fold() -> bool {
    std::env::var_os("OXIDELICA_OLD_OUTSIDE_FOLD").is_some()
}

/// The name a system of equations with a right-hand side of several
/// columns is called by: `dgesv` with the count of rows and of columns
/// written in front, since a side of any width cannot be told from the
/// count of numbers alone. A name of the compiler's own, with a `$` no
/// model can write.
pub const SOLVE_COLUMNS: &str = "$dgesv_columns";

/// Whether the eigenvalues of a Hessenberg matrix are left to whoever
/// has LAPACK, as they were before: the switch that lets one binary
/// give both numbers.
fn hessenberg_off() -> bool {
    std::env::var_os("OXIDELICA_NO_DHSEQR").is_some()
}

/// Whether the fit held to equations is left to whoever has LAPACK, as
/// it was before: the switch that lets one binary give both numbers.
fn constrained_fit_off() -> bool {
    std::env::var_os("OXIDELICA_NO_DGGLSE").is_some()
}

/// Whether a body of this name is one written here.
pub fn written_here(called: &str) -> bool {
    called == SOLVE_COLUMNS
        || (called == "dhseqr" && !hessenberg_off())
        || (called == "dgglse" && !constrained_fit_off())
        || matches!(
            called,
            "ModelicaRandom_xorshift64star"
                | "ModelicaRandom_xorshift128plus"
                | "ModelicaRandom_xorshift1024star"
                | "dgesv"
                | "dgelsy"
                | "dgesvd"
                | "dgetrf"
                | "dgetri"
        )
}

/// How many numbers a body of this name takes and how many it answers
/// with, given how many each of its arguments came to.
///
/// Some bodies work on whatever size they are handed - a system of
/// equations is as wide as its matrix - so the shape is a question
/// about the call rather than about the name alone. `None` where
/// nobody here answers for the name, or where what it was handed is
/// not a shape it works on.
pub fn shape(called: &str, given: &[usize]) -> Option<(usize, usize)> {
    let all: usize = given.iter().sum();
    match (called, given) {
        // Two halves of a state in; a value and the two halves of the
        // next state out. However the declaration grouped them, what
        // the body takes is the two numbers.
        ("ModelicaRandom_xorshift64star", _) if all == 2 => Some((2, 3)),
        // Four halves of a state in; a value and the four halves out.
        ("ModelicaRandom_xorshift128plus", _) if all == 4 => Some((4, 5)),
        // Thirty-two halves and the place the generator is looking at;
        // a value, the halves again, and the place it moved to.
        ("ModelicaRandom_xorshift1024star", _) if all == 33 => Some((33, 34)),
        // A square matrix and a right-hand side of its width; the
        // solution and word of whether there was one.
        ("dgesv", [square, width]) if *width * *width == *square && *width > 0 => {
            Some((all, width + 1))
        }
        // The two counts, the matrix, the right-hand side and the
        // condition number. The counts themselves are not in view
        // here, only how many numbers each argument came to; the
        // answer's length is known where the call was laid out, and
        // what is checked here is that the grouping is the one that
        // place writes.
        ("dgelsy", [1, 1, matrix, side, 1]) if *matrix > 0 && *side > 0 => Some((all, 0)),
        // The two counts and the matrix; the answer's length is known
        // where the call was laid out, as it is for the fit above.
        ("dgesvd", [1, 1, matrix]) if *matrix > 0 => Some((all, 0)),
        ("dgetrf", [1, 1, matrix]) if *matrix > 0 => Some((all, 0)),
        // The two counts, a square matrix and a side as tall as it.
        (SOLVE_COLUMNS, [1, 1, square, side]) => {
            let width = (1..=*square).find(|w| w * w == *square)?;
            (side.is_multiple_of(width) && *side > 0).then_some((all, side + 1))
        }
        // A square factorization and its pivots: the width is in the
        // count, as it is for a system of equations above.
        ("dgetri", [square, width]) if *width * *width == *square && *width > 0 => {
            Some((all, square + 1))
        }
        // A square matrix and nothing beside it, which is how the call
        // for the eigenvalues alone arrives. Any other grouping asks
        // for the Schur form as well, and that is not written here.
        ("dhseqr", [square]) => {
            let width = (1..=*square).find(|w| w * w >= *square)?;
            (width * width == *square).then(|| (all, hessenberg_answers(width)))
        }
        // The three counts, the matrix and its side, the equations and
        // theirs: both matrices are as wide as each other. The answer's
        // length is known where the call was laid out.
        ("dgglse", [1, 1, 1, matrix, rows, held, equations])
            if *rows > 0
                && *equations > 0
                && matrix.is_multiple_of(*rows)
                && *matrix > 0
                && matrix / rows * equations == *held =>
        {
            Some((all, 0))
        }
        _ => None,
    }
}

/// What a body of this name makes of these numbers.
///
/// `None` where nobody here answers for the name, or where it was
/// handed the wrong count - which the caller has already checked, and
/// which is a mistake in the compiler rather than in a model.
pub fn answer(called: &str, given: &[f64]) -> Option<Vec<f64>> {
    match (called, given) {
        ("ModelicaRandom_xorshift64star", [low, high]) => {
            let (state, value) = xorshift64star(halves_to_state(*low, *high));
            let (low, high) = state_to_halves(state);
            Some(vec![value, low, high])
        }
        ("ModelicaRandom_xorshift128plus", [a, b, c, d]) => {
            let mut state = [halves_to_state(*a, *b), halves_to_state(*c, *d)];
            let value = xorshift128plus(&mut state);
            let (low0, high0) = state_to_halves(state[0]);
            let (low1, high1) = state_to_halves(state[1]);
            Some(vec![value, low0, high0, low1, high1])
        }
        ("ModelicaRandom_xorshift1024star", _) if given.len() == 33 => {
            let mut state = [0u64; 16];
            for (at, held) in state.iter_mut().enumerate() {
                *held = halves_to_state(given[at * 2], given[at * 2 + 1]);
            }
            let mut at = given[32] as i64 as usize;
            let value = xorshift1024star(&mut state, &mut at);
            let mut answer = vec![value];
            for held in state {
                let (low, high) = state_to_halves(held);
                answer.push(low);
                answer.push(high);
            }
            answer.push(at as f64);
            Some(answer)
        }
        // The matrix comes row by row and the right-hand side after
        // it, which is how a value written out arrives.
        ("dgesv", _) => {
            let width = square_and_side(given.len())?;
            let mut answer = solve(&given[..given.len() - width], &given[given.len() - width..])?;
            // Whether there was a solution, the way LAPACK says it: a
            // zero where all went well.
            answer.push(0.0);
            Some(answer)
        }
        // The counts, the matrix row by row, then the side row by row;
        // each column is solved on its own and the answer is laid out
        // row by row again, with word of how it went at the end.
        (SOLVE_COLUMNS, [n, columns, rest @ ..]) => {
            let (n, columns) = (whole(*n)?, whole(*columns)?);
            if n == 0 || rest.len() != n * n + n * columns {
                return None;
            }
            let (matrix, side) = rest.split_at(n * n);
            let mut answer = vec![0.0; n * columns];
            for column in 0..columns {
                let b: Vec<f64> = (0..n).map(|row| side[row * columns + column]).collect();
                let x = solve(matrix, &b)?;
                for (row, value) in x.into_iter().enumerate() {
                    answer[row * columns + column] = value;
                }
            }
            answer.push(0.0);
            Some(answer)
        }
        // The count of rows and of columns come first, since a matrix
        // and a right-hand side of any width cannot be told apart by
        // how many numbers they come to; then the matrix row by row,
        // the right-hand side row by row, and the condition number the
        // rank is judged by.
        ("dgelsy", [rows, columns, rest @ ..]) => {
            let (rows, columns) = (whole(*rows)?, whole(*columns)?);
            let (rcond, numbers) = rest.split_last()?;
            let (matrix, side) = numbers.split_at_checked(rows * columns)?;
            if rows == 0 || side.len() % rows != 0 {
                return None;
            }
            let (solved, rank) = least_squares(matrix, rows, columns, side, *rcond)?;
            let mut answer = solved;
            // Whether all went well, and the rank the matrix was
            // judged to have, the way LAPACK says them.
            answer.push(0.0);
            answer.push(rank as f64);
            Some(answer)
        }
        // The counts of rows and of columns, then the matrix row by
        // row; the singular values, the left vectors and the right
        // vectors transposed, each row by row, and word of how it went.
        ("dgesvd", [rows, columns, matrix @ ..]) => {
            let (rows, columns) = (whole(*rows)?, whole(*columns)?);
            if rows == 0 || columns == 0 || matrix.len() != rows * columns {
                return None;
            }
            let (sigma, u, vt, converged) = singular_values(matrix, rows, columns);
            let mut answer = sigma;
            answer.extend(u);
            answer.extend(vt);
            answer.push(if converged { 0.0 } else { 1.0 });
            Some(answer)
        }
        // The counts, then the matrix row by row; the factors in one
        // matrix row by row, the pivots, and word of how it went.
        ("dgetrf", [rows, columns, matrix @ ..]) => {
            let (rows, columns) = (whole(*rows)?, whole(*columns)?);
            if rows == 0 || columns == 0 || matrix.len() != rows * columns {
                return None;
            }
            let (mut answer, pivots, info) = factorized(matrix, rows, columns);
            answer.extend(pivots.iter().map(|at| *at as f64));
            answer.push(info as f64);
            Some(answer)
        }
        // The factors row by row and the pivots after them; the
        // inverse row by row and word of how it went.
        ("dgetri", _) => {
            let width = square_and_side(given.len())?;
            let (factors, pivots) = given.split_at(width * width);
            let pivots: Vec<usize> = pivots.iter().map(|at| whole(*at)).collect::<Option<_>>()?;
            Some(match inverted(factors, &pivots, width) {
                Some(mut inverse) => {
                    inverse.push(0.0);
                    inverse
                }
                // A zero on the diagonal: LAPACK answers with where it
                // is, and leaves the matrix as it was handed.
                None => {
                    let at = (0..width)
                        .find(|k| factors[k * width + k] == 0.0)
                        .unwrap_or(0);
                    let mut kept = factors.to_vec();
                    kept.push((at + 1) as f64);
                    kept
                }
            })
        }
        // The matrix row by row; the real parts, the imaginary parts
        // and word of how it went, then the three outputs LAPACK works
        // in. The declaration calls those unspecified where only the
        // eigenvalues are asked for, so they are no number rather than
        // a zero somebody might believe.
        ("dhseqr", _) => {
            let width = (1..=given.len()).find(|w| w * w >= given.len())?;
            if width * width != given.len() {
                return None;
            }
            let (real, imaginary, info) = hessenberg_eigenvalues(given, width);
            let mut answer = real;
            answer.extend(imaginary);
            answer.push(info as f64);
            answer.resize(hessenberg_answers(width), f64::NAN);
            Some(answer)
        }
        // The rows and columns of the matrix and the count of the
        // equations, then the matrix, its side, the equations and
        // theirs; the solution and word of how it went.
        ("dgglse", [rows, columns, equations, rest @ ..]) => {
            let (rows, columns) = (whole(*rows)?, whole(*columns)?);
            let equations = whole(*equations)?;
            let (matrix, rest) = rest.split_at_checked(rows * columns)?;
            let (side, rest) = rest.split_at_checked(rows)?;
            let (held, to) = rest.split_at_checked(equations * columns)?;
            if to.len() != equations || !constrained_fit_fits(rows, columns, equations) {
                return None;
            }
            Some(match constrained_fit(matrix, side, held, to, columns) {
                Ok(mut solved) => {
                    solved.push(0.0);
                    solved
                }
                Err(info) => {
                    let mut nothing = vec![f64::NAN; columns];
                    nothing.push(info as f64);
                    nothing
                }
            })
        }
        _ => None,
    }
}

/// How many numbers `dgetrf` answers with for a matrix of this many
/// rows and columns: the factors, the pivots, and word of how it went.
pub fn factorization_answers(rows: usize, columns: usize) -> usize {
    rows * columns + rows.min(columns) + 1
}

/// The factorization `A = P L U` of a matrix given row by row, the way
/// LAPACK's `dgetrf` writes it: `L` below the diagonal with the ones
/// on it left unwritten, `U` on and above it, both row by row in one
/// matrix; the pivots counted from one, each naming the row the step
/// of that number swapped its own with; and zero, or the step whose
/// pivot was exactly zero, counted from one.
///
/// Partial pivoting - the largest entry left in the column comes to
/// the diagonal - which is the rule LAPACK follows, so the pivots are
/// the ones it would give.
pub fn factorized(matrix: &[f64], rows: usize, columns: usize) -> (Vec<f64>, Vec<usize>, usize) {
    let mut a = matrix.to_vec();
    let mut pivots = Vec::new();
    let mut info = 0;
    for step in 0..rows.min(columns) {
        let pick = (step..rows)
            .max_by(|x, y| {
                a[x * columns + step]
                    .abs()
                    .partial_cmp(&a[y * columns + step].abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(step);
        pivots.push(pick + 1);
        if a[pick * columns + step] == 0.0 {
            if info == 0 {
                info = step + 1;
            }
            continue;
        }
        if pick != step {
            for c in 0..columns {
                a.swap(step * columns + c, pick * columns + c);
            }
        }
        let top = a[step * columns + step];
        for below in step + 1..rows {
            let share = a[below * columns + step] / top;
            a[below * columns + step] = share;
            for c in step + 1..columns {
                a[below * columns + c] -= share * a[step * columns + c];
            }
        }
    }
    (a, pivots, info)
}

/// The inverse of a square matrix from its factors and pivots as
/// [`factorized`] writes them, row by row; `None` where `U` has a zero
/// on its diagonal.
///
/// Each column of the identity, its rows swapped as the pivots say, is
/// solved through `L` downwards and `U` upwards.
pub fn inverted(factors: &[f64], pivots: &[usize], width: usize) -> Option<Vec<f64>> {
    if pivots.len() != width || (0..width).any(|k| factors[k * width + k] == 0.0) {
        return None;
    }
    let mut inverse = vec![0.0; width * width];
    for column in 0..width {
        let mut x: Vec<f64> = (0..width)
            .map(|r| f64::from(u8::from(r == column)))
            .collect();
        for (step, pivot) in pivots.iter().enumerate() {
            let with = pivot.checked_sub(1).filter(|at| *at < width)?;
            x.swap(step, with);
        }
        for r in 0..width {
            let known: f64 = (0..r).map(|c| factors[r * width + c] * x[c]).sum();
            x[r] -= known;
        }
        for r in (0..width).rev() {
            let known: f64 = (r + 1..width).map(|c| factors[r * width + c] * x[c]).sum();
            x[r] = (x[r] - known) / factors[r * width + r];
        }
        for (r, value) in x.into_iter().enumerate() {
            inverse[r * width + column] = value;
        }
    }
    Some(inverse)
}

/// How many numbers `dgesvd` answers with for a matrix of this many
/// rows and columns: the singular values, the two square matrices of
/// vectors, and word of how it went.
pub fn singular_value_answers(rows: usize, columns: usize) -> usize {
    rows.min(columns) + rows * rows + columns * columns + 1
}

/// The singular value decomposition `A = U S V^T` of a matrix given
/// row by row: the singular values largest first, `U` and `V^T` each
/// square and written row by row, and whether it converged.
///
/// What LAPACK's `dgesvd` answers, by a different road: one-sided
/// Jacobi. Pairs of columns of `A` are turned against each other until
/// every pair is at right angles, and the same turns applied to the
/// identity build `V`. The columns' lengths are then the singular
/// values, and each column over its length a left vector. Where there
/// are fewer non-zero values than rows, `U` is completed by the unit
/// vectors made orthogonal to what it already has. The signs of paired
/// vectors may differ from LAPACK's, which every correct decomposition
/// is free to do: the product is the same.
pub fn singular_values(
    matrix: &[f64],
    rows: usize,
    columns: usize,
) -> (Vec<f64>, Vec<f64>, Vec<f64>, bool) {
    // Columns, each as a vector of its own.
    let mut w: Vec<Vec<f64>> = (0..columns)
        .map(|c| (0..rows).map(|r| matrix[r * columns + c]).collect())
        .collect();
    let mut v: Vec<Vec<f64>> = (0..columns)
        .map(|c| (0..columns).map(|r| f64::from(u8::from(r == c))).collect())
        .collect();
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(a, b)| a * b).sum::<f64>();
    // A column turned down to rounding has nothing left to be at right
    // angles with: a matrix of less than full rank leaves as many such
    // columns as it lacks rank, and turning one against another is
    // rounding turned against rounding, which never settles. So a pair
    // with a column that small is not turned. The mark is the square of
    // what rounding leaves of the whole matrix, with room for the
    // number of terms each product adds up.
    let total: f64 = matrix.iter().map(|x| x * x).sum();
    let spread = (f64::EPSILON * rows.max(columns) as f64).powi(2);
    let negligible = total * spread;
    let old = old_outside_fold();
    let mut converged = false;
    for _sweep in 0..100 {
        let mut turned = false;
        for i in 0..columns {
            for j in i + 1..columns {
                let alpha = dot(&w[i], &w[i]);
                let beta = dot(&w[j], &w[j]);
                let gamma = dot(&w[i], &w[j]);
                if gamma == 0.0 || gamma.abs() <= f64::EPSILON * (alpha * beta).sqrt() {
                    continue;
                }
                if !old && (alpha <= negligible || beta <= negligible) {
                    continue;
                }
                turned = true;
                let zeta = (beta - alpha) / (2.0 * gamma);
                let t = zeta.signum() / (zeta.abs() + (1.0 + zeta * zeta).sqrt());
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = c * t;
                for pair in [&mut w, &mut v] {
                    let (left, right) = pair.split_at_mut(j);
                    for (a, b) in left[i].iter_mut().zip(right[0].iter_mut()) {
                        let (x, y) = (*a, *b);
                        *a = c * x - s * y;
                        *b = s * x + c * y;
                    }
                }
            }
        }
        if !turned {
            converged = true;
            break;
        }
    }
    // Largest first, the columns of `V` following their own.
    let lengths: Vec<f64> = w.iter().map(|column| dot(column, column).sqrt()).collect();
    let mut order: Vec<usize> = (0..columns).collect();
    order.sort_by(|a, b| {
        lengths[*b]
            .partial_cmp(&lengths[*a])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let kept = rows.min(columns);
    let sigma: Vec<f64> = order[..kept].iter().map(|at| lengths[*at]).collect();
    // The left vectors: each column over its length where it has one,
    // then the unit vectors, every candidate made orthogonal to those
    // already taken and kept only if something of it is left.
    let mut u: Vec<Vec<f64>> = Vec::new();
    let first = sigma.first().copied().unwrap_or(0.0);
    let candidates = order[..kept]
        .iter()
        .filter(|at| lengths[**at] > first * f64::EPSILON * rows.max(columns) as f64)
        .map(|at| {
            w[*at]
                .iter()
                .map(|x| x / lengths[*at])
                .collect::<Vec<f64>>()
        })
        .chain((0..rows).map(|k| (0..rows).map(|r| f64::from(u8::from(r == k))).collect()));
    for mut candidate in candidates {
        if u.len() == rows {
            break;
        }
        // Twice, so what rounding left of the first pass goes too.
        for _ in 0..2 {
            for taken in &u {
                let share = dot(&candidate, taken);
                for (x, t) in candidate.iter_mut().zip(taken) {
                    *x -= share * t;
                }
            }
        }
        let length = dot(&candidate, &candidate).sqrt();
        if length > 1e-8 {
            u.push(candidate.iter().map(|x| x / length).collect());
        }
    }
    // Written row by row: `U[r][k]` is component `r` of vector `k`,
    // and `V^T[k][c]` is component `c` of the `k`th right vector.
    let u_rows: Vec<f64> = (0..rows)
        .flat_map(|r| u.iter().map(move |column| column[r]))
        .collect();
    let vt_rows: Vec<f64> = order.iter().flat_map(|at| v[*at].clone()).collect();
    (sigma, u_rows, vt_rows, converged)
}

/// How many numbers `dgelsy` answers with for a matrix of this many
/// rows and columns and a right-hand side of this many columns: the
/// solution, as tall as the taller of the two sides, then word of how
/// it went and the rank.
pub fn least_squares_answers(rows: usize, columns: usize, sides: usize) -> usize {
    rows.max(columns) * sides + 2
}

/// A count carried as a number, back as a count.
fn whole(value: f64) -> Option<usize> {
    (value >= 0.0 && value.fract() == 0.0).then_some(value as usize)
}

/// The least-squares solution of `A X = B` with the smallest norm, the
/// matrix and the right-hand side given row by row; the answer written
/// row by row as tall as the taller of the matrix's two sides, with the
/// rank the matrix was judged to have.
///
/// What LAPACK's `dgelsy` answers. The columns are taken in order of
/// what is left of them, each cleared below the diagonal by a
/// reflection, and the rank is where a diagonal entry falls below
/// `rcond` times the first. With every column independent the answer
/// is read back from the bottom up. With fewer, the remaining freedom
/// is spent on the shortest answer: of every `y` the kept rows `W`
/// allow, `W^T (W W^T)^-1 c` is the one nearest nothing. Rows past the
/// column count carry nothing a caller reads - `leastSquares` keeps the
/// first `columns` - and are written as zeros.
pub fn least_squares(
    matrix: &[f64],
    rows: usize,
    columns: usize,
    side: &[f64],
    rcond: f64,
) -> Option<(Vec<f64>, usize)> {
    let sides = side.len() / rows.max(1);
    let mut a: Vec<Vec<f64>> = matrix.chunks(columns.max(1)).map(<[f64]>::to_vec).collect();
    let mut b: Vec<Vec<f64>> = side.chunks(sides.max(1)).map(<[f64]>::to_vec).collect();
    if columns == 0 {
        a = vec![Vec::new(); rows];
    }
    let mut order: Vec<usize> = (0..columns).collect();
    let steps = rows.min(columns);
    let mut rank = 0;
    let mut first = 0.0;
    for step in 0..steps {
        // The column with the most left in it below this row.
        let left = |a: &[Vec<f64>], c: usize| (step..rows).map(|r| a[r][c] * a[r][c]).sum::<f64>();
        let pick = (step..columns).max_by(|x, y| {
            left(&a, *x)
                .partial_cmp(&left(&a, *y))
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        for row in a.iter_mut() {
            row.swap(step, pick);
        }
        order.swap(step, pick);
        let norm = left(&a, step).sqrt();
        if step == 0 {
            first = norm;
        }
        if norm == 0.0 || norm <= rcond.abs() * first {
            break;
        }
        // A reflection taking the column below the diagonal to zero.
        let alpha = if a[step][step] > 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = (step..rows).map(|r| a[r][step]).collect();
        v[0] -= alpha;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv > 0.0 {
            reflect(&mut a[step..], step..columns, &v, vv);
            reflect(&mut b[step..], 0..sides, &v, vv);
        }
        rank += 1;
    }
    let tall = rows.max(columns);
    let mut answer = vec![0.0; tall * sides];
    for k in 0..sides {
        let c: Vec<f64> = (0..rank).map(|r| b[r][k]).collect();
        let y: Vec<f64> = if rank == columns {
            let mut y = vec![0.0; rank];
            for r in (0..rank).rev() {
                let known: f64 = (r + 1..rank).map(|j| a[r][j] * y[j]).sum();
                y[r] = (c[r] - known) / a[r][r];
            }
            y
        } else {
            // The kept rows, upper trapezoidal, and the shortest `y`
            // they allow.
            let gram: Vec<f64> = (0..rank)
                .flat_map(|i| {
                    let a = &a;
                    (0..rank).map(move |j| (i.max(j)..columns).map(|t| a[i][t] * a[j][t]).sum())
                })
                .collect();
            let z = solve(&gram, &c)?;
            (0..columns)
                .map(|t| (0..rank.min(t + 1)).map(|i| a[i][t] * z[i]).sum())
                .collect()
        };
        for (place, value) in order.iter().zip(y) {
            answer[place * sides + k] = value;
        }
    }
    Some((answer, rank))
}

/// One reflection `I - 2 v v^T / (v^T v)` applied to the named columns
/// of the rows given, which start where `v` does.
fn reflect(rows: &mut [Vec<f64>], columns: std::ops::Range<usize>, v: &[f64], vv: f64) {
    for c in columns {
        let dot: f64 = rows.iter().zip(v).map(|(row, x)| x * row[c]).sum();
        let share = 2.0 * dot / vv;
        for (row, x) in rows.iter_mut().zip(v) {
            row[c] -= share * x;
        }
    }
}

/// Whether a fit held to equations is one LAPACK's `dgglse` takes:
/// no more equations than unknowns, and no more unknowns than rows and
/// equations together.
pub fn constrained_fit_fits(rows: usize, columns: usize, equations: usize) -> bool {
    rows > 0 && equations > 0 && equations <= columns && columns <= rows + equations
}

/// The `x` that brings `A x` nearest `c` among those with `B x = d`
/// exactly, the matrices given row by row.
///
/// What LAPACK's `dgglse` answers, by way of the null space. The
/// reflections `Q` that bring `B^T` to an upper triangle `R` split
/// `x = Q [y; z]`: the equations read `R^T y = d` and settle `y`, and
/// `z` is free, so it is the ordinary fit of what is left of `c` over
/// the last columns of `A Q`.
///
/// Refused by number, as LAPACK does it: 1 where the equations depend
/// on one another, 2 where the matrix and the equations together leave
/// an unknown undecided. LAPACK looks for a zero exactly; here what is
/// rounding beside the size of the row or the matrix counts as one.
fn constrained_fit(
    matrix: &[f64],
    side: &[f64],
    held: &[f64],
    to: &[f64],
    columns: usize,
) -> Result<Vec<f64>, usize> {
    let (rows, equations) = (side.len(), to.len());
    let rounding = 8.0 * f64::EPSILON * (rows.max(columns) as f64);
    // `B^T` and `A^T` side by side, so that one reflection serves both:
    // what it does to the rows of `A^T` is what `Q` does to the columns
    // of `A`.
    let mut turned: Vec<Vec<f64>> = (0..columns)
        .map(|j| {
            let of_held = (0..equations).map(|i| held[i * columns + j]);
            let of_matrix = (0..rows).map(|i| matrix[i * columns + j]);
            of_held.chain(of_matrix).collect()
        })
        .collect();
    let mut mirrors: Vec<(Vec<f64>, f64)> = Vec::new();
    for step in 0..equations {
        let whole_row = turned.iter().map(|r| r[step] * r[step]).sum::<f64>().sqrt();
        let mut v: Vec<f64> = turned[step..].iter().map(|r| r[step]).collect();
        let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm <= rounding * whole_row {
            return Err(1);
        }
        v[0] += norm.copysign(v[0]);
        let vv: f64 = v.iter().map(|x| x * x).sum();
        reflect(&mut turned[step..], step..equations + rows, &v, vv);
        mirrors.push((v, vv));
    }
    let mut x = vec![0.0; columns];
    for i in 0..equations {
        let known: f64 = (0..i).map(|j| turned[j][i] * x[j]).sum();
        x[i] = (to[i] - known) / turned[i][i];
    }
    let free = columns - equations;
    // With as many equations as unknowns nothing is left to fit.
    if free > 0 {
        let left: Vec<f64> = (0..rows)
            .map(|i| {
                let settled = (0..equations).map(|j| turned[j][equations + i] * x[j]);
                side[i] - settled.sum::<f64>()
            })
            .collect();
        let over: Vec<f64> = (0..rows)
            .flat_map(|i| turned[equations..].iter().map(move |r| r[equations + i]))
            .collect();
        // The fit judges a column by the largest it was handed. Here the
        // measure is the whole matrix: where the equations have taken
        // all of it, the largest that is left is rounding itself.
        let size = matrix.iter().map(|a| a * a).sum::<f64>().sqrt();
        let largest = (0..free)
            .map(|j| (0..rows).map(|i| over[i * free + j].powi(2)).sum::<f64>())
            .fold(0.0, f64::max)
            .sqrt();
        if largest <= rounding * size {
            return Err(2);
        }
        let (z, rank) =
            least_squares(&over, rows, free, &left, rounding * size / largest).ok_or(2_usize)?;
        if rank < free {
            return Err(2);
        }
        x[equations..].copy_from_slice(&z[..free]);
    }
    let mut x: Vec<Vec<f64>> = x.into_iter().map(|value| vec![value]).collect();
    for (step, (v, vv)) in mirrors.iter().enumerate().rev() {
        reflect(&mut x[step..], 0..1, v, *vv);
    }
    Ok(x.into_iter().flatten().collect())
}

/// How many numbers `dhseqr` answers with for a matrix of this width:
/// the two parts of each eigenvalue, word of how it went, the two
/// matrices it would write and the room it works in.
fn hessenberg_answers(width: usize) -> usize {
    2 * width + 1 + 2 * width * width + 3 * width
}

/// How often one eigenvalue may be swept for before it is given up.
const HESSENBERG_SWEEPS: usize = 30;

/// The eigenvalues of an upper Hessenberg matrix given row by row: the
/// real parts, the imaginary parts, and zero where all were found.
///
/// What LAPACK's `dhseqr` answers when asked for the eigenvalues alone,
/// by the QR iteration of Francis with two shifts at a time, the `hqr`
/// of EISPACK. Of a complex pair the one with the positive imaginary
/// part comes first. An eigenvalue that does not settle is named by its
/// place, counted from one; those after it stand and the rest are no
/// numbers. Below the first subdiagonal nothing is read.
fn hessenberg_eigenvalues(matrix: &[f64], width: usize) -> (Vec<f64>, Vec<f64>, usize) {
    let mut a: Vec<Vec<f64>> = matrix.chunks(width).map(<[f64]>::to_vec).collect();
    for (i, row) in a.iter_mut().enumerate() {
        let below = i.saturating_sub(1);
        row[..below].fill(0.0);
    }
    let size: f64 = a.iter().flatten().map(|x| x.abs()).sum();
    let mut real = vec![f64::NAN; width];
    let mut imaginary = vec![f64::NAN; width];
    // What the exceptional shifts have taken off the diagonal so far.
    let mut taken = 0.0;
    // How many eigenvalues are still to be found; they are found from
    // the bottom up.
    let mut open = width;
    let mut sweeps = 0;
    while open > 0 {
        let last = open - 1;
        // The smallest block at the bottom that stands on its own.
        let mut first = last;
        while first > 0 {
            let beside = a[first - 1][first - 1].abs() + a[first][first].abs();
            let beside = if beside == 0.0 { size } else { beside };
            if a[first][first - 1].abs() <= f64::EPSILON * beside {
                a[first][first - 1] = 0.0;
                break;
            }
            first -= 1;
        }
        let corner = a[last][last];
        if first == last {
            real[last] = corner + taken;
            imaginary[last] = 0.0;
            open -= 1;
            sweeps = 0;
            continue;
        }
        let above = a[last - 1][last - 1];
        let across = a[last][last - 1] * a[last - 1][last];
        if first + 1 == last {
            let half = 0.5 * (above - corner);
            let under = half * half + across;
            let root = under.abs().sqrt();
            let base = corner + taken;
            if under >= 0.0 {
                let far = half + root.copysign(half);
                real[last - 1] = base + far;
                real[last] = if far == 0.0 {
                    base
                } else {
                    base - across / far
                };
                imaginary[last - 1] = 0.0;
                imaginary[last] = 0.0;
            } else {
                real[last - 1] = base + half;
                real[last] = base + half;
                imaginary[last - 1] = root;
                imaginary[last] = -root;
            }
            open -= 2;
            sweeps = 0;
            continue;
        }
        if sweeps == HESSENBERG_SWEEPS {
            return (real, imaginary, open);
        }
        let mut shifts = (corner, above, across);
        if sweeps == 10 || sweeps == 20 {
            // A matrix that turns into itself under the ordinary shifts
            // is knocked off its round with one of no meaning.
            taken += corner;
            for (i, row) in a.iter_mut().enumerate().take(open) {
                row[i] -= corner;
            }
            let s = a[last][last - 1].abs() + a[last - 1][last - 2].abs();
            shifts = (0.75 * s, 0.75 * s, -0.4375 * s * s);
        }
        sweeps += 1;
        francis_sweep(&mut a, first, last, shifts);
    }
    (real, imaginary, 0)
}

/// One sweep of the QR iteration over the block from `first` to `last`,
/// both shifts at once: the two values of the corner and the product
/// across it.
fn francis_sweep(a: &mut [Vec<f64>], first: usize, last: usize, shifts: (f64, f64, f64)) {
    let (x, y, w) = shifts;
    // Where the sweep may start: as low as two small subdiagonals in a
    // row allow.
    let mut start = last - 2;
    let (mut p, mut q, mut r);
    loop {
        let z = a[start][start];
        let (from_x, from_y) = (x - z, y - z);
        p = (from_x * from_y - w) / a[start + 1][start] + a[start][start + 1];
        q = a[start + 1][start + 1] - z - from_x - from_y;
        r = a[start + 2][start + 1];
        let s = p.abs() + q.abs() + r.abs();
        p /= s;
        q /= s;
        r /= s;
        if start == first {
            break;
        }
        let small = a[start][start - 1].abs() * (q.abs() + r.abs());
        let beside = a[start - 1][start - 1].abs() + z.abs() + a[start + 1][start + 1].abs();
        if small <= f64::EPSILON * p.abs() * beside {
            break;
        }
        start -= 1;
    }
    for i in start + 2..=last {
        a[i][i - 2] = 0.0;
        if i != start + 2 {
            a[i][i - 3] = 0.0;
        }
    }
    for k in start..last {
        // The last reflection of the sweep has two rows, the rest three.
        let three = k + 1 != last;
        let mut scale = 0.0;
        if k != start {
            p = a[k][k - 1];
            q = a[k + 1][k - 1];
            r = if three { a[k + 2][k - 1] } else { 0.0 };
            scale = p.abs() + q.abs() + r.abs();
            if scale != 0.0 {
                p /= scale;
                q /= scale;
                r /= scale;
            }
        }
        let s = (p * p + q * q + r * r).sqrt().copysign(p);
        if s == 0.0 {
            continue;
        }
        if k != start {
            a[k][k - 1] = -s * scale;
        } else if first != start {
            a[k][k - 1] = -a[k][k - 1];
        }
        p += s;
        let mirror = [p / s, q / s, r / s];
        q /= p;
        r /= p;
        #[allow(
            clippy::needless_range_loop,
            reason = "changes a column of three rows; not every clippy flags it"
        )]
        for j in k..=last {
            let mut sum = a[k][j] + q * a[k + 1][j];
            if three {
                sum += r * a[k + 2][j];
                a[k + 2][j] -= sum * mirror[2];
            }
            a[k + 1][j] -= sum * mirror[1];
            a[k][j] -= sum * mirror[0];
        }
        for row in &mut a[first..=last.min(k + 3)] {
            let mut sum = mirror[0] * row[k] + mirror[1] * row[k + 1];
            if three {
                sum += mirror[2] * row[k + 2];
                row[k + 2] -= sum * r;
            }
            row[k + 1] -= sum * q;
            row[k] -= sum;
        }
    }
}

/// The width of a square matrix followed by a right-hand side of that
/// width, from how many numbers there are in all.
fn square_and_side(all: usize) -> Option<usize> {
    (1..=all).find(|width| width * width + width == all)
}

/// Solve `A x = b` for `x`, the matrix given row by row.
///
/// Gaussian elimination with partial pivoting, which is what LAPACK's
/// `dgesv` does: the largest remaining entry of a column is brought to
/// the diagonal, the rows below it are cleared, and the answer is read
/// back from the bottom up. `None` where the matrix turns out to be
/// singular, which is what a zero pivot means.
pub fn solve(matrix: &[f64], side: &[f64]) -> Option<Vec<f64>> {
    let width = side.len();
    if width == 0 {
        return Some(Vec::new());
    }
    let mut rows: Vec<Vec<f64>> = matrix.chunks(width).map(<[f64]>::to_vec).collect();
    let mut side = side.to_vec();
    for step in 0..width {
        // The largest entry of this column, so that dividing by it
        // loses as little as it can.
        let pivot = (step..width).max_by(|a, b| {
            rows[*a][step]
                .abs()
                .partial_cmp(&rows[*b][step].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if rows[pivot][step] == 0.0 {
            return None;
        }
        rows.swap(step, pivot);
        side.swap(step, pivot);
        for below in step + 1..width {
            let share = rows[below][step] / rows[step][step];
            if share == 0.0 {
                continue;
            }
            let cleared: Vec<f64> = rows[step][step..].iter().map(|at| share * at).collect();
            for (cell, taken) in rows[below][step..].iter_mut().zip(cleared) {
                *cell -= taken;
            }
            side[below] -= share * side[step];
        }
    }
    let mut answer = vec![0.0; width];
    for step in (0..width).rev() {
        let known: f64 = (step + 1..width).map(|c| rows[step][c] * answer[c]).sum();
        answer[step] = (side[step] - known) / rows[step][step];
    }
    Some(answer)
}

/// One round of the xorshift64\* generator: the state it moves to, and
/// the number it draws.
///
/// Three shifts and three exclusive-ors move the state; the number is
/// the state times a fixed odd multiplier, scaled into `(0, 1]`. The
/// algorithm is Vigna's and is published; the constants below are the
/// ones the standard library's C uses, so a model gets the same stream
/// here as it would there.
pub fn xorshift64star(state: u64) -> (u64, f64) {
    let mut state = state;
    state ^= state >> 12;
    state ^= state << 25;
    state ^= state >> 27;
    let drawn = state.wrapping_mul(2685821657736338717);
    (state, drawn_to_number(drawn))
}

/// One draw of the xorshift128+ generator: the state moves on and the
/// number it lands on is read off the second half of it.
///
/// The two halves are swapped every draw, so what is written back is
/// the state the standard library's own C writes back - which is what
/// makes two tools draw the same stream from the same seed.
pub fn xorshift128plus(state: &mut [u64; 2]) -> f64 {
    let mut s1 = state[0];
    let s0 = state[1];
    state[0] = s0;
    s1 ^= s1 << 23;
    state[1] = (s1 ^ s0 ^ (s1 >> 17) ^ (s0 >> 26)).wrapping_add(s0);
    drawn_to_number(state[1])
}

/// One draw of the xorshift1024* generator: sixteen words of state and
/// the place the generator is looking at, which moves on with it.
pub fn xorshift1024star(state: &mut [u64; 16], at: &mut usize) -> f64 {
    let s0 = state[*at & 15];
    *at = (*at + 1) & 15;
    let mut s1 = state[*at];
    s1 ^= s1 << 31;
    s1 ^= s1 >> 11;
    let s0 = s0 ^ (s0 >> 30);
    state[*at] = s0 ^ s1;
    let drawn = state[*at].wrapping_mul(1181783497276652981);
    drawn_to_number(drawn)
}

/// The number a word of state stands for: read as signed, scaled by
/// two to the minus sixty-fourth, and moved half a step up so that
/// what comes out lies between nothing and one rather than either
/// side of the middle. That last half is what the standard library's
/// own C does, and a generator is only useful if every tool draws the
/// same stream from the same seed.
fn drawn_to_number(word: u64) -> f64 {
    word as i64 as f64 * 5.421_010_862_427_522e-20 + 0.5
}

/// The two halves Modelica carries a state in, put back together.
///
/// A state is 64 bits and an `Integer` is 32, so the standard library
/// keeps one as two of them - the low half first, as a little-endian
/// machine lays them out, which is what its C reads. Each half arrives
/// as a number because that is all the run carries, and a 32-bit whole
/// number is exact in one.
fn halves_to_state(low: f64, high: f64) -> u64 {
    let half = |value: f64| (value as i64 as u32) as u64;
    half(low) | (half(high) << 32)
}

/// The same, taken apart again, each half signed the way an `Integer`
/// is.
fn state_to_halves(state: u64) -> (f64, f64) {
    let half = |value: u64| ((value & 0xffff_ffff) as u32 as i32) as f64;
    (half(state), half(state >> 32))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stream the algorithm draws, checked against what its own
    /// definition gives step by step. A generator is only useful if
    /// every tool draws the same numbers from the same seed, so this
    /// is the one place where copying the constants is the point.
    #[test]
    fn a_state_moves_the_way_the_algorithm_says() {
        // Worked by hand from the definition: 1 shifted and xored
        // three times.
        let mut state: u64 = 1;
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let (moved, drawn) = xorshift64star(1);
        assert_eq!(moved, state);
        assert!(drawn > 0.0 && drawn <= 1.0, "{drawn}");

        // A state of zero stays zero, which is why the standard
        // library refuses a seed of zero and uses a prime instead.
        // The number it stands for is the middle of the range: a word
        // is read as signed and moved half a step up, so nothing is
        // a half rather than a nothing.
        assert_eq!(xorshift64star(0), (0, 0.5));

        // The stream, against the standard library's own C run on the
        // same seed: `x*INVM64 + 0.5` of the word the state moved to.
        // Copied from a run of that C rather than worked out here,
        // because agreeing with it is the whole point.
        let (_, first) = xorshift64star(1);
        assert!((first - 0.780_835_050_050_359_6).abs() < 1e-15, "{first}");

        // The other two generators the standard library ships, each
        // moving its state the way its own definition says.
        let mut pair = [1u64, 2];
        let drawn = xorshift128plus(&mut pair);
        assert!((0.0..=1.0).contains(&drawn), "{drawn}");
        // `s1 = 1` shifted and xored against `s0 = 2`, plus `s0`.
        let (mut s1, s0) = (1u64, 2u64);
        s1 ^= s1 << 23;
        let expected = (s1 ^ s0 ^ (s1 >> 17) ^ (s0 >> 26)).wrapping_add(s0);
        assert_eq!(pair, [2, expected]);

        let mut long = [0u64; 16];
        long[0] = 1;
        long[1] = 2;
        let mut at = 0usize;
        let drawn = xorshift1024star(&mut long, &mut at);
        assert!((0.0..=1.0).contains(&drawn), "{drawn}");
        // The place moved on by one, and the word it now looks at is
        // the two words it was drawn from.
        assert_eq!(at, 1);
        let (mut s1, s0) = (2u64, 1u64);
        s1 ^= s1 << 31;
        s1 ^= s1 >> 11;
        assert_eq!(long[1], (s0 ^ (s0 >> 30)) ^ s1);
    }

    #[test]
    fn a_state_survives_being_carried_as_two_integers() {
        for state in [1u64, 0, u64::MAX, 1 << 63, 0x1234_5678_9abc_def0] {
            let (low, high) = state_to_halves(state);
            assert_eq!(halves_to_state(low, high), state, "{state}");
            // Each half is a whole number an `Integer` could hold.
            for half in [low, high] {
                assert!(half.fract() == 0.0 && half.abs() <= 2147483648.0, "{half}");
            }
        }
    }

    /// A system whose answer is known by putting it back in, and one
    /// that has no answer at all.
    #[test]
    fn a_system_is_solved_by_clearing_it_column_by_column() {
        // 2x + y = 3, x + 3y = 5 has x = 0.8, y = 1.4.
        let answer = solve(&[2.0, 1.0, 1.0, 3.0], &[3.0, 5.0]).unwrap();
        assert!((answer[0] - 0.8).abs() < 1e-12, "{answer:?}");
        assert!((answer[1] - 1.4).abs() < 1e-12, "{answer:?}");

        // A pivot that has to be swapped in from below: the first
        // column starts at zero.
        let swapped = solve(&[0.0, 1.0, 1.0, 0.0], &[2.0, 3.0]).unwrap();
        assert_eq!(swapped, vec![3.0, 2.0]);

        // One equation, and a bigger one checked by putting the answer
        // back where it came from.
        assert_eq!(solve(&[4.0], &[8.0]), Some(vec![2.0]));
        let rows = [2.0, 1.0, -1.0, -3.0, -1.0, 2.0, -2.0, 1.0, 2.0];
        let side = [8.0, -11.0, -3.0];
        let answer = solve(&rows, &side).unwrap();
        for (row, wanted) in rows.chunks(3).zip(side) {
            let got: f64 = row.iter().zip(&answer).map(|(a, x)| a * x).sum();
            assert!((got - wanted).abs() < 1e-12, "{got} against {wanted}");
        }

        // Two equations saying the same thing have no one answer.
        assert_eq!(solve(&[1.0, 2.0, 2.0, 4.0], &[3.0, 6.0]), None);
        // Nothing to solve is nothing to answer with.
        assert_eq!(solve(&[], &[]), Some(Vec::new()));

        // Through the name it is called by outside: the matrix row by
        // row, the side after it, and word of how it went at the end.
        let told = super::answer("dgesv", &[2.0, 1.0, 1.0, 3.0, 3.0, 5.0]).unwrap();
        assert_eq!(told.len(), 3);
        assert_eq!(told[2], 0.0);
        assert!((told[0] - 0.8).abs() < 1e-12, "{told:?}");
        assert_eq!(shape("dgesv", &[4, 2]), Some((6, 3)));
        assert_eq!(shape("dgesv", &[4, 3]), None);

        // A side of several columns, with the counts in front: each
        // column is its own system, and the answer comes back row by
        // row with word of how it went at the end.
        let told = super::answer(
            SOLVE_COLUMNS,
            &[
                2.0, 3.0, 1.0, 2.0, 3.0, 4.0, 4.0, 8.0, -12.0, 6.0, 12.0, -18.0,
            ],
        )
        .unwrap();
        let want = [-2.0, -4.0, 6.0, 3.0, 6.0, -9.0, 0.0];
        assert!(
            told.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
            "{told:?}"
        );
        assert_eq!(shape(SOLVE_COLUMNS, &[1, 1, 4, 6]), Some((12, 7)));
        assert_eq!(shape(SOLVE_COLUMNS, &[1, 1, 4, 5]), None);
        assert_eq!(shape(SOLVE_COLUMNS, &[1, 1, 3, 6]), None);
        assert!(written_here(SOLVE_COLUMNS));
        // A count of numbers that is not the one the counts promise.
        assert_eq!(super::answer(SOLVE_COLUMNS, &[2.0, 3.0, 1.0, 2.0]), None);
        assert_eq!(super::answer(SOLVE_COLUMNS, &[0.0, 3.0]), None);
        // A singular matrix has no answer for any column.
        assert_eq!(
            super::answer(
                SOLVE_COLUMNS,
                &[2.0, 2.0, 1.0, 2.0, 2.0, 4.0, 1.0, 0.0, 2.0, 0.0]
            ),
            None
        );
    }

    /// A fit through points that do not lie on the line, one that
    /// cannot tell two columns apart, one with more unknowns than
    /// equations, and the shapes a call is refused for.
    #[test]
    fn a_least_squares_fit_is_the_shortest_of_the_best() {
        // Four points about `2.1 u + 1.1`: the normal equations give
        // that slope and intercept exactly.
        let rows = [0.0, 1.0, 1.0, 1.0, 2.0, 1.0, 3.0, 1.0];
        let (x, rank) = least_squares(&rows, 4, 2, &[1.0, 3.5, 5.0, 7.5], 1e-13).unwrap();
        assert_eq!(rank, 2);
        assert_eq!(x.len(), 4, "as tall as the taller side");
        assert!((x[0] - 2.1).abs() < 1e-12, "{x:?}");
        assert!((x[1] - 1.1).abs() < 1e-12, "{x:?}");

        // Two columns the same: rank one, and of every answer that
        // fits, the shortest splits the weight evenly.
        let (x, rank) = least_squares(&[1.0, 1.0, 2.0, 2.0], 2, 2, &[2.0, 4.0], 1e-10).unwrap();
        assert_eq!(rank, 1);
        assert!(
            (x[0] - 1.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12,
            "{x:?}"
        );

        // One equation in two unknowns, `x + y = 2`: the shortest answer
        // is one apiece, and it comes out as long as the columns.
        let (x, rank) = least_squares(&[1.0, 1.0], 1, 2, &[2.0], 0.0).unwrap();
        assert_eq!(rank, 1);
        assert!(
            (x[0] - 1.0).abs() < 1e-12 && (x[1] - 1.0).abs() < 1e-12,
            "{x:?}"
        );

        // A matrix of nothing but zeros has rank nothing and answers
        // with zeros.
        let (x, rank) = least_squares(&[0.0, 0.0], 2, 1, &[1.0, 1.0], 0.0).unwrap();
        assert_eq!((x, rank), (vec![0.0, 0.0], 0));

        // Through the name it is called by: the counts first, then the
        // matrix, the side and the condition number; the answer, then
        // word of how it went and the rank.
        let told = super::answer("dgelsy", &[2.0, 1.0, 3.0, 4.0, 6.0, 8.0, 0.0]).unwrap();
        assert_eq!(told.len(), least_squares_answers(2, 1, 1));
        assert!((told[0] - 2.0).abs() < 1e-12, "{told:?}");
        assert_eq!(&told[2..], &[0.0, 1.0]);
        assert_eq!(shape("dgelsy", &[1, 1, 8, 4, 1]), Some((15, 0)));
        assert_eq!(shape("dgelsy", &[1, 1, 8, 4]), None);
        assert_eq!(shape("dgelsy", &[1, 1, 0, 4, 1]), None);
        // Counts that are not counts, a matrix short of what they
        // promise, and a side that is not a whole number of columns.
        assert_eq!(super::answer("dgelsy", &[1.5, 1.0, 3.0, 6.0, 0.0]), None);
        assert_eq!(super::answer("dgelsy", &[2.0, 2.0, 3.0, 0.0]), None);
        assert_eq!(
            super::answer("dgelsy", &[2.0, 1.0, 3.0, 4.0, 6.0, 0.0]),
            None
        );
        assert_eq!(super::answer("dgelsy", &[0.0, 1.0, 0.0]), None);
        assert_eq!(super::answer("dgelsy", &[1.0]), None);
    }

    /// A decomposition whose values are known, one taller than wide and
    /// one with a value of nothing, each put back together; and the
    /// shapes a call is refused for.
    #[test]
    fn a_singular_value_decomposition_puts_the_matrix_back_together() {
        fn rebuilt(sigma: &[f64], u: &[f64], vt: &[f64], rows: usize, columns: usize) -> Vec<f64> {
            (0..rows * columns)
                .map(|at| {
                    let (i, j) = (at / columns, at % columns);
                    (0..sigma.len())
                        .map(|k| u[i * rows + k] * sigma[k] * vt[k * columns + j])
                        .sum()
                })
                .collect()
        }
        fn orthogonal(q: &[f64], width: usize) -> bool {
            (0..width).all(|a| {
                (0..width).all(|b| {
                    let dot: f64 = (0..width)
                        .map(|r| q[r * width + a] * q[r * width + b])
                        .sum();
                    (dot - f64::from(u8::from(a == b))).abs() < 1e-12
                })
            })
        }
        // `A^T A = [25, 20; 20, 25]`: eigenvalues 45 and 5.
        let a = [3.0, 0.0, 4.0, 5.0];
        let (sigma, u, vt, converged) = singular_values(&a, 2, 2);
        assert!(converged);
        assert!((sigma[0] - 45f64.sqrt()).abs() < 1e-12, "{sigma:?}");
        assert!((sigma[1] - 5f64.sqrt()).abs() < 1e-12, "{sigma:?}");
        for (got, want) in rebuilt(&sigma, &u, &vt, 2, 2).iter().zip(&a) {
            assert!((got - want).abs() < 1e-12);
        }
        assert!(orthogonal(&u, 2) && orthogonal(&vt, 2));

        // Three rows of two, the second column twice the first: rank
        // one, a value of nothing, and `U` still completed to a square
        // of three orthogonal vectors.
        let tall = [1.0, 2.0, 2.0, 4.0, 2.0, 4.0];
        let (sigma, u, vt, _) = singular_values(&tall, 3, 2);
        assert_eq!(sigma.len(), 2);
        // Rank one, so the one value is the whole of the matrix's
        // length: the root of the sum of its squares, 45.
        assert!((sigma[0] - 45f64.sqrt()).abs() < 1e-12, "{sigma:?}");
        assert!(sigma[1].abs() < 1e-12, "{sigma:?}");
        assert_eq!(u.len(), 9);
        assert!(orthogonal(&u, 3) && orthogonal(&vt, 2));
        for (got, want) in rebuilt(&sigma, &u, &vt, 3, 2).iter().zip(&tall) {
            assert!((got - want).abs() < 1e-12);
        }

        // Through the name: counts, matrix; values, `U`, `V^T`, word.
        let told = answer("dgesvd", &[2.0, 2.0, 3.0, 0.0, 4.0, 5.0]).unwrap();
        assert_eq!(told.len(), singular_value_answers(2, 2));
        assert!((told[0] - 45f64.sqrt()).abs() < 1e-12);
        assert_eq!(told[told.len() - 1], 0.0);
        assert_eq!(shape("dgesvd", &[1, 1, 4]), Some((6, 0)));
        assert_eq!(shape("dgesvd", &[1, 1, 0]), None);
        assert_eq!(answer("dgesvd", &[2.0, 2.0, 3.0]), None);
        assert_eq!(answer("dgesvd", &[0.0, 2.0]), None);
        assert_eq!(answer("dgesvd", &[1.5, 2.0, 3.0, 0.0, 4.0]), None);
    }

    /// A wide matrix of less than full rank converges, and the right
    /// vectors past its rank are its null space.
    #[test]
    fn a_rank_deficient_matrix_is_decomposed_to_convergence() {
        // `[B, B]` of a 3 by 3 `B`: six columns, rank three, so three
        // columns are turned down to nothing, and nothing turned
        // against nothing is rounding turned against rounding. The
        // test library asks this of `nullSpace` over `[A1, A1]`.
        let b = [4.0, -1.0, 2.0, 0.5, 3.0, -2.0, 1.0, 1.5, 5.0];
        let matrix: Vec<f64> = (0..3)
            .flat_map(|r| (0..6).map(move |c| b[r * 3 + c % 3]))
            .collect();
        let (sigma, u, vt, converged) = singular_values(&matrix, 3, 6);
        assert!(converged, "a matrix of rank three did not converge");
        assert_eq!(sigma.len(), 3);
        assert!(sigma[2] > 1e-3, "the three kept values are not zero");
        for (at, want) in matrix.iter().enumerate() {
            let (i, j) = (at / 6, at % 6);
            let got: f64 = (0..3)
                .map(|k| u[i * 3 + k] * sigma[k] * vt[k * 6 + j])
                .sum();
            assert!((got - want).abs() < 1e-12, "{got} against {want}");
        }
        // The last three rows of `V^T` span the null space.
        for k in 3..6 {
            for r in 0..3 {
                let product: f64 = (0..6).map(|c| matrix[r * 6 + c] * vt[k * 6 + c]).sum();
                assert!(product.abs() < 1e-12, "A v = {product}");
            }
        }
    }

    /// Asks `dhseqr` through its name and holds every value to `want`,
    /// in the order LAPACK gives them.
    fn eigenvalues_are(matrix: &[f64], want: &[(f64, f64)]) {
        let width = want.len();
        let told = answer("dhseqr", matrix).unwrap();
        assert_eq!(told[2 * width], 0.0, "{told:?}");
        for (at, (real, imaginary)) in want.iter().enumerate() {
            assert!(
                (told[at] - real).abs() < 1e-13 && (told[width + at] - imaginary).abs() < 1e-13,
                "{:?} against {want:?}",
                &told[..2 * width]
            );
        }
        // What the declaration calls unspecified is no number.
        assert_eq!(
            shape("dhseqr", &[width * width]),
            Some((width * width, told.len()))
        );
        assert!(told[2 * width + 1..].iter().all(|x| x.is_nan()));
    }

    /// The eigenvalues of a Hessenberg matrix against ones known by
    /// other means, and the shapes the call is refused for.
    #[test]
    fn the_eigenvalues_of_a_hessenberg_matrix_are_found() {
        // The companion matrix of `2 z^3 - 4 z^2 - 2 z - 1`, which is
        // the polynomial the test library asks the roots of.
        eigenvalues_are(
            &[2.0, 1.0, 0.5, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0],
            &[
                (2.483682570698014, 0.0),
                (-0.24184128534900592, 0.37792428248764653),
                (-0.24184128534900592, -0.37792428248764653),
            ],
        );
        // Of a triangle the diagonal, and of one number the number.
        eigenvalues_are(
            &[3.0, 5.0, -2.0, 0.0, -1.0, 4.0, 0.0, 0.0, 7.0],
            &[(3.0, 0.0), (-1.0, 0.0), (7.0, 0.0)],
        );
        eigenvalues_are(&[-4.5], &[(-4.5, 0.0)]);
        eigenvalues_are(&[2.0, 1.0, 1.0, 2.0], &[(3.0, 0.0), (1.0, 0.0)]);

        // More than the one matrix, and one that is not square.
        assert_eq!(shape("dhseqr", &[9, 1]), None);
        assert_eq!(shape("dhseqr", &[8]), None);
        assert_eq!(shape("dhseqr", &[0]), None);
        assert_eq!(answer("dhseqr", &[1.0, 2.0]), None);
        assert_eq!(answer("dhseqr", &[]), None);
    }

    /// The matrix that moves each unknown one place on is its own QR
    /// step: without the exceptional shift the iteration stands still.
    #[test]
    fn a_matrix_that_goes_round_is_knocked_off_its_round() {
        let round = [
            0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0,
        ];
        let told = answer("dhseqr", &round).unwrap();
        assert_eq!(told[8], 0.0);
        // The four fourth roots of one, in whatever order.
        for (real, imaginary) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            assert!(
                (0..4)
                    .any(|k| (told[k] - real).abs() < 1e-13
                        && (told[4 + k] - imaginary).abs() < 1e-13),
                "{:?}",
                &told[..8]
            );
        }
        let up = (0..4).find(|k| told[4 + k] > 0.5).unwrap();
        assert!(told[5 + up] < -0.5, "the positive of a pair comes first");
    }

    /// A matrix wide enough to be swept in blocks keeps the sum of its
    /// eigenvalues, the sum of their squares and, where one is not to
    /// be found, says which.
    #[test]
    fn a_wide_hessenberg_matrix_keeps_its_traces() {
        let width = 8;
        let entry = |i: usize, j: usize| match i <= j + 1 {
            true => ((i * 7 + j * 3) % 11) as f64 - 4.5,
            false => 0.0,
        };
        let mut matrix: Vec<f64> = (0..width * width)
            .map(|at| entry(at / width, at % width))
            .collect();
        let told = answer("dhseqr", &matrix).unwrap();
        assert_eq!(told[2 * width], 0.0);
        let once: f64 = (0..width).map(|i| entry(i, i)).sum();
        let twice: f64 = (0..width)
            .flat_map(|i| (0..width).map(move |j| entry(i, j) * entry(j, i)))
            .sum();
        let (real, imaginary) = (&told[..width], &told[width..2 * width]);
        assert!((real.iter().sum::<f64>() - once).abs() < 1e-11);
        let squares: f64 = real
            .iter()
            .zip(imaginary)
            .map(|(re, im)| re * re - im * im)
            .sum();
        assert!((squares - twice).abs() < 1e-10, "{squares} against {twice}");

        // No sweep settles a matrix that holds no number.
        matrix[width + 1] = f64::NAN;
        let told = answer("dhseqr", &matrix).unwrap();
        assert!(told[2 * width] > 0.0);
    }

    /// A fit held to equations: one that meets everything, one with
    /// something left over, one with nothing left to choose, and the
    /// two LAPACK refuses by number.
    #[test]
    fn a_fit_held_to_equations_keeps_them() {
        fn asked(a: &[f64], c: &[f64], b: &[f64], d: &[f64]) -> Option<Vec<f64>> {
            let columns = b.len() / d.len();
            let mut given = vec![c.len() as f64, columns as f64, d.len() as f64];
            for part in [a, c, b, d] {
                given.extend(part);
            }
            answer("dgglse", &given)
        }
        fn is(told: Option<Vec<f64>>, want: &[f64]) {
            let told = told.unwrap();
            assert_eq!(told.len(), want.len());
            for (got, want) in told.iter().zip(want) {
                assert!((got - want).abs() < 1e-12, "{told:?}");
            }
        }
        // The case of the test library: two rows, one equation, three
        // unknowns, and everything met.
        is(
            asked(
                &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
                &[0.0, -2.0],
                &[4.0, 3.0, 0.0],
                &[2.0],
            ),
            &[-4.0, 6.0, -8.0 / 3.0, 0.0],
        );
        // `x - y = 1/2` held while three rows pull: the residual is
        // `{13/12, -5/12, -1/3}` and does not go away.
        let (a, c) = ([1.0, 0.0, 0.0, 1.0, 1.0, 1.0], [1.0, 2.0, 4.0]);
        is(
            asked(&a, &c, &[1.0, -1.0], &[0.5]),
            &[25.0 / 12.0, 19.0 / 12.0, 0.0],
        );
        // As many equations as unknowns: the rows have no say.
        is(
            asked(&a, &c, &[1.0, 1.0, 1.0, -1.0], &[3.0, 1.0]),
            &[2.0, 1.0, 0.0],
        );
        // One equation written twice.
        let told = asked(&a, &c, &[0.1, 0.7, 0.3, 2.1], &[1.0, 3.0]).unwrap();
        assert_eq!(told[2], 1.0);
        assert!(told[0].is_nan() && told[1].is_nan());
        // Rows that say no more than the equation does.
        let told = asked(&[0.1, 0.7, 0.3, 2.1], &[1.0, 2.0], &[0.2, 1.4], &[1.0]).unwrap();
        assert_eq!(told[2], 2.0);

        assert_eq!(shape("dgglse", &[1, 1, 1, 6, 2, 3, 1]), Some((15, 0)));
        assert_eq!(shape("dgglse", &[1, 1, 1, 6, 2, 2, 1]), None);
        assert_eq!(shape("dgglse", &[6, 2, 3, 1]), None);
        // Three unknowns against one row and one equation, and a list
        // short of what its counts promise.
        assert_eq!(
            asked(&[1.0, 2.0, 3.0], &[1.0], &[1.0, 0.0, 0.0], &[1.0]),
            None
        );
        assert_eq!(answer("dgglse", &[1.0, 1.0, 1.0, 2.0, 3.0]), None);
    }

    /// The factorization LAPACK's `dgetrf` writes, its pivots, and the
    /// inverse `dgetri` reads back out of them.
    #[test]
    fn a_factorization_gives_the_inverse_back() {
        // `[1, 2; 3, 4]`: the 3 comes to the top, `L` is `1/3` below
        // it and `U` is `[3, 4; 0, 2/3]`.
        let (lu, pivots, info) = factorized(&[1.0, 2.0, 3.0, 4.0], 2, 2);
        assert_eq!((pivots.clone(), info), (vec![2, 2], 0));
        assert!((lu[0] - 3.0).abs() < 1e-15 && (lu[1] - 4.0).abs() < 1e-15);
        assert!((lu[2] - 1.0 / 3.0).abs() < 1e-15);
        assert!((lu[3] - 2.0 / 3.0).abs() < 1e-15);
        // The inverse of `[1, 2; 3, 4]` is `[-2, 1; 3/2, -1/2]`.
        let inverse = inverted(&lu, &pivots, 2).unwrap();
        for (got, want) in inverse.iter().zip([-2.0, 1.0, 1.5, -0.5]) {
            assert!((got - want).abs() < 1e-12, "{inverse:?}");
        }
        // A singular matrix says at which step its pivot was nothing,
        // and there is no inverse to take.
        let (lu, pivots, info) = factorized(&[1.0, 2.0, 2.0, 4.0], 2, 2);
        assert_eq!(info, 2);
        assert_eq!(inverted(&lu, &pivots, 2), None);

        // Through the names they are called by.
        let told = answer("dgetrf", &[2.0, 2.0, 1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(told.len(), factorization_answers(2, 2));
        assert_eq!(&told[4..], &[2.0, 2.0, 0.0]);
        assert_eq!(shape("dgetrf", &[1, 1, 4]), Some((6, 0)));
        assert_eq!(answer("dgetrf", &[2.0, 2.0, 1.0]), None);
        let back = answer("dgetri", &told[..6]).unwrap();
        assert_eq!(back.len(), 5);
        assert!((back[0] + 2.0).abs() < 1e-12 && back[4] == 0.0, "{back:?}");
        assert_eq!(shape("dgetri", &[4, 2]), Some((6, 5)));
        assert_eq!(shape("dgetri", &[4, 3]), None);
        // A zero on the diagonal hands the matrix back with where it is.
        let kept = answer("dgetri", &[1.0, 2.0, 0.0, 0.0, 1.0, 2.0]).unwrap();
        assert_eq!(kept, vec![1.0, 2.0, 0.0, 0.0, 2.0]);
    }

    #[test]
    fn the_name_is_what_says_who_answers() {
        assert!(written_here("ModelicaRandom_xorshift64star"));
        // However the two numbers were grouped.
        assert_eq!(shape("ModelicaRandom_xorshift64star", &[2]), Some((2, 3)));
        assert_eq!(
            shape("ModelicaRandom_xorshift64star", &[1, 1]),
            Some((2, 3))
        );
        assert_eq!(shape("ModelicaRandom_xorshift64star", &[3]), None);
        // The other two generators the standard library ships are
        // answered for as well, each by the count it takes.
        assert!(written_here("ModelicaRandom_xorshift1024star"));
        assert_eq!(shape("ModelicaRandom_xorshift128plus", &[4]), Some((4, 5)));
        assert_eq!(shape("ModelicaRandom_xorshift128plus", &[2]), None);
        assert_eq!(
            shape("ModelicaRandom_xorshift1024star", &[32, 1]),
            Some((33, 34))
        );
        // Handed the wrong count, either answers nothing.
        assert!(answer("ModelicaRandom_xorshift1024star", &[1.0]).is_none());
        assert!(answer("ModelicaRandom_xorshift128plus", &[1.0, 2.0]).is_none());
        let long = answer("ModelicaRandom_xorshift1024star", &[1.0; 33]).unwrap();
        assert_eq!(long.len(), 34);
        let pair = answer("ModelicaRandom_xorshift128plus", &[1.0, 0.0, 2.0, 0.0]).unwrap();
        assert_eq!(pair.len(), 5);
        assert!((0.0..=1.0).contains(&pair[0]), "{pair:?}");
        // The right name handed the wrong count answers nothing.
        assert!(answer("ModelicaRandom_xorshift64star", &[1.0]).is_none());

        let drawn = answer("ModelicaRandom_xorshift64star", &[126247697.0, 0.0]).unwrap();
        assert_eq!(drawn.len(), 3);
        assert!(drawn[0] > 0.0 && drawn[0] <= 1.0, "{drawn:?}");
    }
}

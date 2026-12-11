//! Small dense and banded linear algebra, and the Lagrange
//! interpolation the multistep method is written with.
//!
//! Written here rather than taken from a crate, and the reason is
//! recorded because this is the largest hand-rolled piece in the tree
//! that is not obviously one. The compiler's three crates carry a
//! single outside dependency between them, which is a deliberate line
//! and not an accident; and what the solvers actually ask for is a
//! banded factorisation and the coefficients of a non-uniform BDF
//! formula, neither of which a general linear-algebra crate hands over
//! directly. So the choice is four hundred bounded lines against a
//! dependency plus the glue to get those two things out of it.

/// Derivatives of the Lagrange basis polynomials at the first node.
///
/// For nodes `[t0, t1, ...]` the result `c` satisfies
/// `P'(t0) = sum_j c[j] * y_j` for the interpolant `P` through them —
/// exactly the coefficients of a non-uniform BDF formula.
pub(crate) fn lagrange_derivative_coefficients(nodes: &[f64]) -> Vec<f64> {
    let count = nodes.len();
    let mut coefficients = vec![0.0; count];
    // j = 0: sum of reciprocal distances to the other nodes.
    coefficients[0] = nodes[1..].iter().map(|t| 1.0 / (nodes[0] - t)).sum();
    for j in 1..count {
        let mut numerator = 1.0;
        for (m, node) in nodes.iter().enumerate() {
            if m != j && m != 0 {
                numerator *= nodes[0] - node;
            }
        }
        let mut denominator = 1.0;
        for (m, node) in nodes.iter().enumerate() {
            if m != j {
                denominator *= nodes[j] - node;
            }
        }
        coefficients[j] = numerator / denominator;
    }
    coefficients
}

/// Value at `at` of the Lagrange interpolant through `nodes` for
/// component `i` of the stored vectors.
pub(crate) fn lagrange_value(nodes: &[f64], values: &[&[f64]], i: usize, at: f64) -> f64 {
    let mut sum = 0.0;
    for (j, &node) in nodes.iter().enumerate() {
        let mut basis = 1.0;
        for (m, &other) in nodes.iter().enumerate() {
            if m != j {
                basis *= (at - other) / (node - other);
            }
        }
        sum += basis * values[j][i];
    }
    sum
}

/// Extrapolate the history polynomial (component `i`) to `at`.
pub(crate) fn lagrange_extrapolate(nodes: &[f64], values: &[Vec<f64>], i: usize, at: f64) -> f64 {
    let borrowed: Vec<&[f64]> = values.iter().map(|v| v.as_slice()).collect();
    lagrange_value(nodes, &borrowed, i, at)
}

/// Solve `a * x = b` in place by Gaussian elimination with partial
/// pivoting; `None` on a (numerically) singular matrix.
/// Solve a banded system by elimination without pivoting.
///
/// `matrix[i][j - i + band]` holds the entry at row `i`, column `j`, so
/// each row is `2 * band + 1` wide. Skipping the pivot search is what
/// keeps the band narrow, and it is sound for the matrices this is used
/// on: `I - h*c*J` of a diffusion-like system has a diagonal that
/// dominates. A pivot that turns out too small to trust returns `None`
/// and the caller falls back to the dense path.
pub(crate) fn solve_banded(matrix: &mut [Vec<f64>], band: usize, rhs: &[f64]) -> Option<Vec<f64>> {
    let n = rhs.len();
    let width = 2 * band + 1;
    let mut x = rhs.to_vec();
    for i in 0..n {
        let pivot = matrix[i][band];
        if pivot.abs() < 1e-12 {
            return None;
        }
        for r in (i + 1)..(i + band + 1).min(n) {
            let offset = i + band - r;
            let factor = matrix[r][offset] / pivot;
            if factor == 0.0 {
                continue;
            }
            for column in i..(i + band + 1).min(n) {
                let source = matrix[i][column + band - i];
                let target = column + band - r;
                if target < width {
                    matrix[r][target] -= factor * source;
                }
            }
            x[r] -= factor * x[i];
        }
    }
    for i in (0..n).rev() {
        let mut sum = x[i];
        for column in (i + 1)..(i + band + 1).min(n) {
            sum -= matrix[i][column + band - i] * x[column];
        }
        x[i] = sum / matrix[i][band];
    }
    if x.iter().any(|value| !value.is_finite()) {
        return None;
    }
    Some(x)
}

/// Each row divided by its own largest entry, so that a pivot can be
/// judged against the number one rather than against whichever
/// equation of the block happens to carry the largest coefficient.
///
/// Whether a block has one solution does not depend on the units its
/// equations are written in, and dividing a row through is exactly a
/// change of those units - the same equation, stated per unit instead
/// of per thousand. The pivot test compares against the whole
/// matrix's largest entry, though, and that comparison does depend on
/// them: a magnetic circuit carries a permeance near `mu_0` beside a
/// reluctance near its reciprocal in one block by construction, so its
/// Jacobian spans eleven decades while being perfectly invertible, and
/// read unscaled every such block was called underdetermined. Scaled
/// by rows, the quadratic core's block has a smallest singular value
/// of 1.7e-5 against a largest of 2.1 - ill-conditioned, which is a
/// thing a solver lives with, and not at all the same as having a
/// family of solutions.
///
/// The columns are deliberately left alone, and so is the matrix of
/// one row, and the tests are what said so rather than an argument.
/// A column belongs to an unknown, and in exact arithmetic scaling one
/// would be as defensible - but this Jacobian is built by finite
/// differences, so the column of an unknown the residual does not
/// really depend on is not zero, it is noise near 1e-8. Divided by its
/// own largest entry that noise becomes a coefficient of one, and
/// `x = y + 1` beside `y = x - 1` - the same equation twice, which is
/// the thing this check exists to catch - comes back invertible.
/// The single row is the other end of it: scaled, its one entry is
/// always one, so no one-by-one block could ever read singular again,
/// and `1/x = 0` would be answered with a number instead of a
/// refusal. Below two rows there is no spread between equations to
/// take out, which is the whole point of scaling, so there is nothing
/// lost by leaving it.
pub(crate) fn equilibrate_rows(a: &mut [Vec<f64>]) {
    if a.len() < 2 {
        return;
    }
    for row in a.iter_mut() {
        let largest = row.iter().fold(0.0f64, |m, x| m.max(x.abs()));
        // An all-zero row has no scale to be divided by, and it is
        // exactly the row the caller must go on calling singular.
        if largest > 0.0 {
            for value in row.iter_mut() {
                *value /= largest;
            }
        }
    }
}

/// Divide each column through by its own largest entry.
///
/// The same argument as the rows, one axis over, and the flux tubes
/// are where it bites. A magnetic block holds a reluctance near 1e6
/// beside a flux near 1e-5, so every entry of the reluctance's column
/// dwarfs every entry of the flux's, and a pivot judged against the
/// whole matrix's largest entry calls the flux's column dead. The
/// block is plainly invertible - scaling a column is a change of the
/// unit an unknown is measured in, which no honest test may notice -
/// and read unscaled it was refused as underdetermined.
pub(crate) fn equilibrate_columns(a: &mut [Vec<f64>]) {
    let n = a.len();
    if n < 2 {
        return;
    }
    for col in 0..n {
        let largest = a.iter().fold(0.0f64, |m, row| m.max(row[col].abs()));
        // An all-zero column has no scale, and it is exactly the
        // column the caller must go on calling dead.
        if largest > 0.0 {
            for row in a.iter_mut() {
                row[col] /= largest;
            }
        }
    }
}

/// Divide the rows through by their own largest entry, then the
/// columns, so that neither the units of the equations nor those of the
/// unknowns is what a pivot is judged on.
///
/// The order is not a matter of taste. A column's largest entry read
/// before the rows are is the unit of whichever equation shouts loudest
/// in it rather than the unit of its unknown: in an induction machine
/// at rest one row ties two voltages together with coefficients near
/// 3e3, and dividing their columns by that crushed every other row that
/// told the two apart, leaving a pivot of 7e-9 on a block whose pivot
/// is 7e-6 unscaled. `columns_first` keeps the old order for the
/// measurement of the change.
pub(crate) fn equilibrate_both(a: &mut [Vec<f64>], columns_first: bool) {
    if columns_first {
        equilibrate_columns(a);
        equilibrate_rows(a);
    } else {
        equilibrate_rows(a);
        equilibrate_columns(a);
    }
}

/// Whether a scaled Jacobian reads as singular: it will not solve, or
/// its smallest pivot is under 1e-7 of its own largest entry.
pub(crate) fn reads_singular(m: &[Vec<f64>]) -> bool {
    let scale = m
        .iter()
        .flat_map(|row| row.iter())
        .fold(0.0f64, |a, x| a.max(x.abs()));
    solve_linear(&mut m.to_vec(), &vec![1.0; m.len()]).is_none()
        || smallest_pivot(&mut m.to_vec()) <= 1e-7 * scale.max(1.0)
}

/// Whether an unscaled converged block is underdetermined: it reads
/// singular with its units taken out in the order `columns_first`
/// names, and - unless `one_order` - in the other order too.
///
/// Each order is right for one shape and wrong for another. An
/// induction machine at rest needs its rows divided first, or a row
/// of 3e3 takes two voltage columns and crushes the row that tells
/// them apart. A Spice3 transistor at t = 0 needs its columns first:
/// its capacitor rows stand at 1e-9 beside a node equation's 1e7, and
/// divided by rows first the pivot is 3e-9 where by columns first the
/// condition is 210. The same equation twice reads singular under any
/// scaling at all, so a block one honest scaling shows determined is
/// determined.
pub(crate) fn reads_underdetermined(
    raw: &[Vec<f64>],
    columns_first: bool,
    one_order: bool,
) -> bool {
    let mut first = raw.to_vec();
    equilibrate_both(&mut first, columns_first);
    if !reads_singular(&first) {
        return false;
    }
    if one_order {
        return true;
    }
    let mut other = raw.to_vec();
    equilibrate_both(&mut other, !columns_first);
    reads_singular(&other)
}

/// The smallest pivot Gaussian elimination with partial pivoting meets
/// on this matrix.
///
/// `solve_linear` answers only "did it come apart", against a floor of
/// 1e-14, which is the right question for arithmetic that is exact but
/// the wrong one for a Jacobian built by finite differences: there, a
/// column that ought to cancel comes back as noise near 1e-8 and reads
/// as a live coefficient. The caller compares this against the
/// matrix's own scale, which is a question about the block rather than
/// about the floating-point format.
/// The row at or below `col` whose entry in that column is largest in
/// magnitude - partial pivoting, asked the same way by the four places
/// here that eliminate. `None` only where the range is empty, which is
/// `col >= n`; `n` is a parameter and not `a.len()`, because
/// `solve_linear` takes it from the right-hand side.
///
/// Written out once because the four askings had quietly drifted apart
/// on a pivot that is not a number. `NaN` never wins this comparison -
/// `partial_cmp` answers `None` there and the fallback is `Equal` - so
/// the search hands back a row whose pivot may be `NaN`, and what
/// happens next differs by caller: `inverse` tests `is_nan()` and
/// refuses, the other three test only a magnitude against a floor, and
/// `NaN < 1e-14` is false. Naming the search does not settle that - each
/// caller still checks the pivot it is given, exactly as before - but it
/// puts the question in one place instead of four.
/// Eliminate one row below the pivot, and give back the factor used.
///
/// The three places here that run a Gaussian elimination all swept a
/// row this way, and two of them wrote it out identically. The third
/// carries a right-hand side, which is why this is the step for one row
/// rather than the whole loop: the factor comes back so that caller
/// applies it to its own vector in the position it always did. Addition
/// of floating-point numbers is not associative, so the order of these
/// operations is part of what the function promises, not an
/// implementation detail - the factor first, then the row swept from
/// `col` up to `n`.
///
/// `n` is the bound, not `a.len()`, for the same reason as in
/// `pivot_row_of`.
pub(crate) fn eliminate_row(a: &mut [Vec<f64>], col: usize, row: usize, n: usize) -> f64 {
    let factor = a[row][col] / a[col][col];
    let (upper, lower) = a.split_at_mut(row);
    for (k, value) in lower[0].iter_mut().enumerate().take(n).skip(col) {
        *value -= factor * upper[col][k];
    }
    factor
}

pub(crate) fn pivot_row_of(a: &[Vec<f64>], col: usize, n: usize) -> Option<usize> {
    (col..n).max_by(|&r1, &r2| {
        a[r1][col]
            .abs()
            .partial_cmp(&a[r2][col].abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    })
}

pub(crate) fn smallest_pivot(a: &mut [Vec<f64>]) -> f64 {
    let n = a.len();
    let mut smallest = f64::INFINITY;
    for col in 0..n {
        let Some(pivot_row) = pivot_row_of(a, col, n) else {
            return 0.0;
        };
        let pivot = a[pivot_row][col].abs();
        smallest = smallest.min(pivot);
        if pivot == 0.0 {
            return 0.0;
        }
        a.swap(col, pivot_row);
        for row in (col + 1)..n {
            eliminate_row(a, col, row, n);
        }
    }
    smallest
}

/// A direction the matrix sends to zero, or `None` if there is none.
///
/// This is what a singular initialisation problem owes its reader.
/// The column elimination stops on is not a fact about the model: the
/// columns are walked in the order the unknowns happen to sit in the
/// vector, so a degeneracy spanning three states is blamed on
/// whichever of them was declared first, and reordering the
/// declarations moves the blame. The null direction is the whole
/// family, and every unknown with a component in it is unpinned.
///
/// Elimination runs as in `solve_linear`. Where a column has no pivot
/// left, that unknown is free: it is set to one and the leading
/// triangular block is solved backwards for the rest. Rows below the
/// failing column have zeros in every earlier column by elimination
/// and a zero in this one by assumption, so they are satisfied too.
pub(crate) fn null_direction(a: &mut [Vec<f64>]) -> Option<Vec<f64>> {
    let n = a.len();
    for col in 0..n {
        let pivot_row = pivot_row_of(a, col, n)?;
        if a[pivot_row][col].abs() < 1e-14 {
            // This unknown is free. Back-substitute the triangular
            // block above it for what the other unknowns must be.
            let mut z = vec![0.0; n];
            z[col] = 1.0;
            for row in (0..col).rev() {
                let mut sum = a[row][col];
                for k in (row + 1)..col {
                    sum += a[row][k] * z[k];
                }
                z[row] = -sum / a[row][row];
            }
            return Some(z);
        }
        a.swap(col, pivot_row);
        for row in (col + 1)..n {
            eliminate_row(a, col, row, n);
        }
    }
    None
}

/// The inverse of a square matrix by Gauss-Jordan elimination with
/// partial pivoting, or `None` where a pivot falls under the same
/// `1e-14` that `solve_linear` refuses on. One elimination for all the
/// columns, so the price is that of one solve and not of `n`.
pub(crate) fn inverse(a: &[Vec<f64>]) -> Option<Vec<Vec<f64>>> {
    let n = a.len();
    let mut m: Vec<Vec<f64>> = a.to_vec();
    let mut inv: Vec<Vec<f64>> = (0..n)
        .map(|i| (0..n).map(|j| if i == j { 1.0 } else { 0.0 }).collect())
        .collect();
    for col in 0..n {
        let pivot_row = pivot_row_of(&m, col, n)?;
        let pivot = m[pivot_row][col].abs();
        if pivot.is_nan() || pivot < 1e-14 {
            return None;
        }
        m.swap(col, pivot_row);
        inv.swap(col, pivot_row);
        let p = m[col][col];
        for k in 0..n {
            m[col][k] /= p;
            inv[col][k] /= p;
        }
        for row in 0..n {
            if row == col {
                continue;
            }
            let factor = m[row][col];
            if factor == 0.0 {
                continue;
            }
            for k in 0..n {
                m[row][k] -= factor * m[col][k];
                inv[row][k] -= factor * inv[col][k];
            }
        }
    }
    Some(inv)
}

/// The rounding a block's solve carries into each of its rows. Each
/// row k brings `source[k]` of its own - an ulp of what it adds up and
/// of what its coefficients carry - and the solve hands that to every
/// unknown through the inverse and back into every row through its
/// coefficients: row i receives the sum over j of |J_ij| times the sum
/// over k of |Jinv_jk| times `source[k]`. `None` where the matrix
/// cannot be inverted, which is a block too singular to say anything
/// about.
pub(crate) fn carried_rounding(jac: &[Vec<f64>], source: &[f64]) -> Option<Vec<f64>> {
    let inv = inverse(jac)?;
    let n = jac.len();
    let noise: Vec<f64> = (0..n)
        .map(|j| (0..n).map(|k| inv[j][k].abs() * source[k]).sum())
        .collect();
    Some(
        (0..n)
            .map(|i| (0..n).map(|j| jac[i][j].abs() * noise[j]).sum())
            .collect(),
    )
}

/// Whether every row of a stalled block stands on the floor of the
/// arithmetic: within four ulps of the loudest number it adds up, or
/// within one ulp of the reach its coefficients carry from its unknowns
/// (`reach[i]`, the sum over j of |J_ij * v_j|), or - where `jac` is
/// given - under the rounding the rest of the block hands it through
/// the solve.
///
/// The last arm is for a row that is small beside its block. The open
/// secondary of `IMC_Transformer` at t = 0 leaves rows whose own
/// currents are 1e-33 A, so their reach is 1e-33 and neither of the
/// first two arms forgives a residual of 1e-33, in a block whose other
/// rows add up 1.4e6 and stand at 2e-10. Whatever the block's rounding
/// is, the solve hands it to every unknown through the inverse and back
/// into each row through its coefficients (`carried_rounding`), and
/// measured there the 1e-33 rows read a carried floor of 1e-32
/// (`/tmp/m376/num/cl.trail`). Asked only where the two cheaper arms
/// said no, so the inverse is paid once, at a refusal.
pub(crate) fn rows_on_floor(
    f: &[f64],
    loud: &[f64],
    reach: &[f64],
    jac: Option<&[Vec<f64>]>,
) -> bool {
    let own = |i: usize| -> bool {
        f[i].abs() <= 4.0 * f64::EPSILON * loud[i].abs() || f[i].abs() <= f64::EPSILON * reach[i]
    };
    if (0..f.len()).all(own) {
        return true;
    }
    let Some(jac) = jac else {
        return false;
    };
    let source: Vec<f64> = (0..f.len())
        .map(|k| f64::EPSILON * (loud[k].abs() + reach[k]))
        .collect();
    let Some(carried) = carried_rounding(jac, &source) else {
        return false;
    };
    (0..f.len()).all(|i| own(i) || f[i].abs() <= carried[i])
}

pub(crate) fn solve_linear(a: &mut [Vec<f64>], b: &[f64]) -> Option<Vec<f64>> {
    let n = b.len();
    let mut x = b.to_vec();
    for col in 0..n {
        let pivot_row = pivot_row_of(a, col, n)?;
        if a[pivot_row][col].abs() < 1e-14 {
            return None;
        }
        a.swap(col, pivot_row);
        x.swap(col, pivot_row);
        for row in (col + 1)..n {
            let factor = eliminate_row(a, col, row, n);
            x[row] -= factor * x[col];
        }
    }
    for col in (0..n).rev() {
        for k in (col + 1)..n {
            let prev = x[k];
            x[col] -= a[col][k] * prev;
        }
        x[col] /= a[col][col];
    }
    Some(x)
}

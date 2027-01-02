//! Quant-owned backend ranking and correlation. No market I/O or strategy matcher.
//! NumPy's original NaN-only pair mask, average ties and row semantics are retained.
use numpy::{
    ndarray::{Array1, Array2, ArrayView2},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};
use std::cmp::Ordering;

mod allocation_decision;
mod alpha158;
mod attribution;
mod combiner;
mod holdings;
mod fundamentals;
mod panel;
mod rolling_ml;
mod temporal;
const ABI: u32 = 10;
fn cmp(a: f64, b: f64) -> Ordering {
    match (a.is_nan(), b.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Greater,
        (false, true) => Ordering::Less,
        (false, false) => a.partial_cmp(&b).unwrap(),
    }
}
#[derive(Debug)]
struct RowOrder {
    indexes: Vec<usize>,
    groups: Vec<(usize, usize)>,
}
fn order(values: &[f64]) -> RowOrder {
    let mut indexes: Vec<_> = (0..values.len()).collect();
    indexes.sort_by(|&a, &b| cmp(values[a], values[b]));
    let mut groups = Vec::new();
    let mut start = 0;
    while start < indexes.len() {
        let mut end = start + 1;
        while end < indexes.len() && values[indexes[end]] == values[indexes[start]] {
            end += 1
        }
        groups.push((start, end));
        start = end;
    }
    RowOrder { indexes, groups }
}
fn masked_ranks(order: &RowOrder, mask: &[bool]) -> Vec<f64> {
    let mut ranks = vec![f64::NAN; order.indexes.len()];
    let mut prior = 0usize;
    for &(a, b) in &order.groups {
        let count = order.indexes[a..b].iter().filter(|&&i| mask[i]).count();
        let rank = prior as f64 + (count as f64 + 1.) * 0.5;
        for &i in &order.indexes[a..b] {
            if mask[i] {
                ranks[i] = rank
            }
        }
        prior += count;
    }
    ranks
}
fn rank_rows_core(a: ArrayView2<'_, f64>) -> Array2<f64> {
    let (rows, cols) = a.dim();
    let mut out = Array2::from_elem((rows, cols), f64::NAN);
    for (i, row) in a.rows().into_iter().enumerate() {
        let values: Vec<_> = row.iter().copied().collect();
        let mask: Vec<_> = values.iter().map(|v| !v.is_nan()).collect();
        for (j, r) in masked_ranks(&order(&values), &mask).into_iter().enumerate() {
            out[(i, j)] = r
        }
    }
    out
}
// NumPy uses an eight-lane pairwise summation for contiguous f64 fast-axis
// reductions. The separate non-fused sums below preserve that calculation order.
fn sum(x: &[f64]) -> f64 {
    if x.len() < 8 {
        return x.iter().fold(-0., |a, b| a + b);
    }
    if x.len() <= 128 {
        let mut r = [0.; 8];
        r.copy_from_slice(&x[..8]);
        let end = x.len() - (x.len() % 8);
        for chunk in x[8..end].chunks_exact(8) {
            for i in 0..8 {
                r[i] += chunk[i]
            }
        }
        let mut total = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
        for v in &x[end..] {
            total += v
        }
        return total;
    }
    let n = (x.len() / 2) / 8 * 8;
    sum(&x[..n]) + sum(&x[n..])
}
fn correlation(left: &[f64], right: &[f64], minimum: i64) -> f64 {
    let both: Vec<_> = left
        .iter()
        .zip(right)
        .map(|(a, b)| !a.is_nan() && !b.is_nan())
        .collect();
    let count = both.iter().filter(|&&v| v).count() as i64;
    if count < minimum || count == 0 {
        return f64::NAN;
    }
    let a: Vec<_> = left
        .iter()
        .zip(&both)
        .map(|(&v, &m)| if m { v } else { 0. })
        .collect();
    let b: Vec<_> = right
        .iter()
        .zip(&both)
        .map(|(&v, &m)| if m { v } else { 0. })
        .collect();
    let ma = sum(&a) / (count as f64);
    let mb = sum(&b) / (count as f64);
    let da: Vec<_> = left
        .iter()
        .zip(&both)
        .map(|(&v, &m)| if m { v - ma } else { 0. })
        .collect();
    let db: Vec<_> = right
        .iter()
        .zip(&both)
        .map(|(&v, &m)| if m { v - mb } else { 0. })
        .collect();
    let ab: Vec<_> = da.iter().zip(&db).map(|(a, b)| a * b).collect();
    let aa: Vec<_> = da.iter().map(|v| v * v).collect();
    let bb: Vec<_> = db.iter().map(|v| v * v).collect();
    sum(&ab) / (sum(&aa) * sum(&bb)).sqrt()
}
fn correlations(
    a: ArrayView2<'_, f64>,
    b: ArrayView2<'_, f64>,
    minimum: i64,
    rank: bool,
) -> PyResult<Array1<f64>> {
    if a.dim() != b.dim() {
        return Err(PyValueError::new_err(
            "correlation arrays must have the same shape",
        ));
    }
    let mut out = Vec::with_capacity(a.nrows());
    for (x, y) in a.rows().into_iter().zip(b.rows()) {
        let mut x: Vec<_> = x.iter().copied().collect();
        let mut y: Vec<_> = y.iter().copied().collect();
        if rank {
            let m: Vec<_> = x
                .iter()
                .zip(&y)
                .map(|(a, b)| !a.is_nan() && !b.is_nan())
                .collect();
            x = masked_ranks(&order(&x), &m);
            y = masked_ranks(&order(&y), &m);
        }
        out.push(correlation(&x, &y, minimum));
    }
    Ok(Array1::from(out))
}
#[pyclass(module = "_talyx_quant_rank")]
struct RankBasis {
    shape: (usize, usize),
    orders: Vec<RowOrder>,
    has_ties: bool,
}
#[pymethods]
impl RankBasis {
    #[new]
    fn new(values: PyReadonlyArray2<'_, f64>) -> PyResult<Self> {
        let a = values.as_array();
        let shape = a.dim();
        if a.len() > i32::MAX as usize {
            return Err(PyValueError::new_err(
                "rank basis exceeds original int32 index domain",
            ));
        }
        let orders: Vec<_> = a
            .rows()
            .into_iter()
            .map(|r| order(&r.iter().copied().collect::<Vec<_>>()))
            .collect();
        let has_ties = orders
            .iter()
            .any(|r| r.groups.iter().any(|(a, b)| b - a > 1));
        Ok(Self {
            shape,
            orders,
            has_ties,
        })
    }
    #[getter]
    fn shape(&self) -> (usize, usize) {
        self.shape
    }
    #[getter]
    fn order<'py>(&self, py: Python<'py>) -> Bound<'py, PyArray1<i32>> {
        let cols = self.shape.1;
        self.orders
            .iter()
            .enumerate()
            .flat_map(|(r, o)| o.indexes.iter().map(move |&i| (r * cols + i) as i32))
            .collect::<Vec<_>>()
            .into_pyarray(py)
    }
    #[getter]
    fn before<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyArray1<i32>>> {
        if !self.has_ties {
            return None;
        }
        let cols = self.shape.1;
        let mut before = Vec::new();
        for (i, o) in self.orders.iter().enumerate() {
            for &(a, b) in &o.groups {
                before.extend(std::iter::repeat_n(
                    if a == 0 {
                        -1
                    } else {
                        (i * cols + a - 1) as i32
                    },
                    b - a,
                ));
            }
        }
        Some(before.into_pyarray(py))
    }
    #[getter]
    fn end<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyArray1<i32>>> {
        if !self.has_ties {
            return None;
        }
        let cols = self.shape.1;
        let mut end = Vec::new();
        for (i, o) in self.orders.iter().enumerate() {
            for &(a, b) in &o.groups {
                end.extend(std::iter::repeat_n((i * cols + b - 1) as i32, b - a));
            }
        }
        Some(end.into_pyarray(py))
    }
    fn ranks<'py>(
        &self,
        py: Python<'py>,
        mask: PyReadonlyArray2<'_, bool>,
    ) -> PyResult<Bound<'py, PyArray2<f64>>> {
        let a = mask.as_array();
        if a.dim() != self.shape {
            return Err(PyValueError::new_err("mask must match rank basis"));
        }
        let mut out = Array2::from_elem(self.shape, f64::NAN);
        for (i, (row, o)) in a.rows().into_iter().zip(&self.orders).enumerate() {
            let m: Vec<_> = row.iter().copied().collect();
            for (j, r) in masked_ranks(o, &m).into_iter().enumerate() {
                out[(i, j)] = r
            }
        }
        Ok(out.into_pyarray(py))
    }
}
#[pyfunction]
fn abi_version() -> u32 {
    ABI
}
#[pyfunction]
fn source_hash() -> &'static str {
    env!("TALYX_QUANT_RANK_SOURCE_HASH")
}
#[pyfunction]
fn rank_rows<'py>(py: Python<'py>, values: PyReadonlyArray2<'_, f64>) -> Bound<'py, PyArray2<f64>> {
    rank_rows_core(values.as_array()).into_pyarray(py)
}
#[pyfunction(signature=(left,right,minimum=3))]
fn row_correlation<'py>(
    py: Python<'py>,
    left: PyReadonlyArray2<'_, f64>,
    right: PyReadonlyArray2<'_, f64>,
    minimum: i64,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    Ok(correlations(left.as_array(), right.as_array(), minimum, false)?.into_pyarray(py))
}
#[pyfunction(signature=(left,right,minimum=3))]
fn rank_correlation<'py>(
    py: Python<'py>,
    left: PyReadonlyArray2<'_, f64>,
    right: PyReadonlyArray2<'_, f64>,
    minimum: i64,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    Ok(correlations(left.as_array(), right.as_array(), minimum, true)?.into_pyarray(py))
}
#[pymodule]
fn _talyx_quant_rank(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(abi_version, m)?)?;
    m.add_function(wrap_pyfunction!(source_hash, m)?)?;
    m.add_function(wrap_pyfunction!(rank_rows, m)?)?;
    m.add_function(wrap_pyfunction!(fundamentals::pit_fact_schedule, m)?)?;
    m.add_function(wrap_pyfunction!(fundamentals::pit_effective_shares_schedule, m)?)?;
    m.add_function(wrap_pyfunction!(fundamentals::pit_trailing_div_schedule, m)?)?;
    m.add_function(wrap_pyfunction!(alpha158::alpha158_structural, m)?)?;
    m.add_function(wrap_pyfunction!(row_correlation, m)?)?;
    m.add_function(wrap_pyfunction!(rank_correlation, m)?)?;
    m.add_class::<RankBasis>()?;
    m.add_function(wrap_pyfunction!(panel::economic_prices, m)?)?;
    m.add_function(wrap_pyfunction!(panel::trade_schedule, m)?)?;
    m.add_function(wrap_pyfunction!(panel::forward_labels, m)?)?;
    m.add_function(wrap_pyfunction!(holdings::hold_rows, m)?)?;
    m.add_function(wrap_pyfunction!(combiner::combine_factors, m)?)?;
    m.add_function(wrap_pyfunction!(rolling_ml::rolling_ml_splits, m)?)?;
    m.add_function(wrap_pyfunction!(rolling_ml::ml_fit_preprocessor, m)?)?;
    m.add_function(wrap_pyfunction!(rolling_ml::ml_transform, m)?)?;
    m.add_function(wrap_pyfunction!(rolling_ml::ml_fold_rows, m)?)?;
    m.add_function(wrap_pyfunction!(
        allocation_decision::allocation_calendar_schedule,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        allocation_decision::allocation_stale_assets,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        allocation_decision::allocation_execution_day,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(
        allocation_decision::allocation_publication_pending,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(attribution::link_attribution, m)?)?;
    m.add_function(wrap_pyfunction!(attribution::group_attribution_inputs, m)?)?;
    m.add_function(wrap_pyfunction!(temporal::period_close_returns, m)?)?;
    m.add_function(wrap_pyfunction!(temporal::funding_intervals, m)?)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn average_ties_and_nan_inf() {
        let x = [3., 1., 1., f64::NAN, f64::INFINITY, -0., 0.];
        let r = masked_ranks(&order(&x), &x.map(|v| !v.is_nan()));
        assert_eq!(r[0], 5.);
        assert_eq!(r[1], 3.5);
        assert_eq!(r[2], 3.5);
        assert!(r[3].is_nan());
        assert_eq!(r[4], 6.);
        assert_eq!(r[5], 1.5);
        assert_eq!(r[6], 1.5);
    }
    #[test]
    fn correlation_constant_and_mask() {
        assert_eq!(correlation(&[1., 2., 3.], &[3., 2., 1.], 3), -1.);
        assert!(correlation(&[1., 1., 1.], &[3., 2., 1.], 3).is_nan());
        assert!(correlation(&[1., 2., f64::NAN], &[1., 2., 3.], 3).is_nan());
    }
}

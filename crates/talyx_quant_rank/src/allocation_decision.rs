//! Allocation's deterministic causal decision preparation and execution-date
//! planning. Python owns the authoritative trading calendars, asset labels,
//! period codes, publication stamps, numerical optimizer and simulated book.
use numpy::{
    ndarray::{Array2, ArrayView1, ArrayView2},
    IntoPyArray, PyArray2, PyReadonlyArray1, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};

fn schedule_core(
    periods: ArrayView1<'_, i64>,
    own: ArrayView2<'_, bool>,
    removed: ArrayView2<'_, bool>,
    first: usize,
) -> PyResult<Vec<(usize, usize, bool)>> {
    let (t, n) = own.dim();
    if periods.len() != t
        || removed.dim() != (t, n)
        || periods.iter().any(|&v| v < 0 || v as usize >= t)
    {
        return Err(PyValueError::new_err(
            "Original calendar periods/membership masks must align",
        ));
    }
    if t < 2 {
        return Ok(Vec::new());
    }
    let common: Vec<bool> = (0..t)
        .map(|i| {
            n == 0
                || ((0..n).all(|j| own[(i, j)] || removed[(i, j)]) && (0..n).any(|j| own[(i, j)]))
        })
        .collect();
    let positions: Vec<usize> = (0..t).filter(|&i| common[i]).collect();
    let mut groups: Vec<Vec<usize>> = vec![Vec::new(); t];
    let mut order = Vec::new();
    for (i, &code) in periods.iter().enumerate() {
        let p = code as usize;
        if groups[p].is_empty() {
            order.push(p);
        }
        groups[p].push(i);
    }
    let mut last_start = None;
    let mut schedule = Vec::new();
    for p in order {
        let inside = &groups[p];
        let planned = inside.iter().rev().find(|&&i| common[i]).copied();
        let decision = match planned.or_else(|| {
            positions
                .iter()
                .find(|&&i| i > *inside.last().unwrap())
                .copied()
        }) {
            Some(value) => value,
            None => continue,
        };
        if decision.saturating_add(1) < first || last_start.is_some_and(|start| decision < start) {
            continue;
        }
        if let Some(&start) = positions.iter().find(|&&i| i > decision) {
            schedule.push((decision, start, planned.is_none() || start > decision + 1));
            last_start = Some(start);
        }
    }
    Ok(schedule)
}
#[pyfunction]
pub fn allocation_calendar_schedule(
    periods: PyReadonlyArray1<'_, i64>,
    own: PyReadonlyArray2<'_, bool>,
    removed: PyReadonlyArray2<'_, bool>,
    first: usize,
) -> PyResult<Vec<(usize, usize, bool)>> {
    schedule_core(
        periods.as_array(),
        own.as_array(),
        removed.as_array(),
        first,
    )
}

fn stale_core(
    traded: ArrayView2<'_, bool>,
    own: ArrayView2<'_, bool>,
    pos: usize,
    threshold: usize,
) -> PyResult<Vec<usize>> {
    let (t, n) = traded.dim();
    if own.dim() != (t, n) || pos >= t || threshold == 0 {
        return Err(PyValueError::new_err(
            "Original own-calendar and observed trading flags must align",
        ));
    }
    let mut stale = Vec::new();
    for j in 0..n {
        let mut missing = 0;
        for i in (0..=pos).rev() {
            if !own[(i, j)] {
                continue;
            }
            if traded[(i, j)] {
                break;
            }
            missing += 1;
            if missing >= threshold {
                stale.push(j);
                break;
            }
        }
    }
    Ok(stale)
}
#[pyfunction]
pub fn allocation_stale_assets(
    traded: PyReadonlyArray2<'_, bool>,
    own: PyReadonlyArray2<'_, bool>,
    pos: usize,
    threshold: usize,
) -> PyResult<Vec<usize>> {
    stale_core(traded.as_array(), own.as_array(), pos, threshold)
}

fn execution_core(
    traded: ArrayView2<'_, bool>,
    start: usize,
    next_pos: usize,
    need: &[usize],
    required: &[usize],
) -> PyResult<Option<(usize, Vec<usize>)>> {
    let (t, n) = traded.dim();
    if next_pos >= t || need.is_empty() || need.iter().chain(required).any(|&j| j >= n) {
        return Err(PyValueError::new_err(
            "Original execution availability indices must align",
        ));
    }
    for i in start..=next_pos {
        if need.iter().any(|&j| traded[(i, j)]) {
            return Ok(Some((
                i,
                required
                    .iter()
                    .filter(|&&j| !traded[(i, j)])
                    .copied()
                    .collect(),
            )));
        }
    }
    Ok(None)
}
#[pyfunction]
pub fn allocation_execution_day(
    traded: PyReadonlyArray2<'_, bool>,
    start: usize,
    next_pos: usize,
    need: Vec<usize>,
    required: Vec<usize>,
) -> PyResult<Option<(usize, Vec<usize>)>> {
    execution_core(traded.as_array(), start, next_pos, &need, &required)
}

fn publication_core(
    returns: ArrayView2<'_, f64>,
    known: ArrayView2<'_, f64>,
    stamp: f64,
) -> PyResult<Option<(Array2<bool>, Array2<f64>)>> {
    let (t, n) = returns.dim();
    if known.dim() != (t, n) {
        return Err(PyValueError::new_err(
            "Original publication and return axes must align",
        ));
    }
    // Integer millisecond timestamps are exact in float64 within this bound.
    // Other types and exceptional magnitudes retain original Pandas path.
    if !stamp.is_finite()
        || stamp.abs() >= 9007199254740992.
        || known
            .iter()
            .any(|v| !v.is_nan() && (!v.is_finite() || v.abs() >= 9007199254740992.))
        || returns
            .iter()
            .any(|v| !v.is_nan() && (!v.is_finite() || v.abs() > 1e100))
    {
        return Ok(None);
    }
    let late = Array2::from_shape_fn((t, n), |(i, j)| known[(i, j)] > stamp);
    let mut pending = Array2::ones((t, n));
    for j in 0..n {
        let mut product = 1.;
        for i in 0..t {
            // Original where(late, 0) followed by 1+returns and cumprod
            // (Pandas default skipna); unavailable NaN output remains NaN
            // while subsequent observations continue from last product.
            let factor = if late[(i, j)] {
                1. + returns[(i, j)]
            } else {
                1.
            };
            if factor.is_nan() {
                pending[(i, j)] = f64::NAN;
                continue;
            }
            product *= factor;
            if !product.is_finite() || product.abs() < 1e-100 || product.abs() > 1e100 {
                return Ok(None);
            }
            pending[(i, j)] = product;
        }
    }
    Ok(Some((late, pending)))
}
#[pyfunction]
pub fn allocation_publication_pending<'py>(
    py: Python<'py>,
    returns: PyReadonlyArray2<'_, f64>,
    known: PyReadonlyArray2<'_, f64>,
    stamp: f64,
) -> PyResult<Option<(Bound<'py, PyArray2<bool>>, Bound<'py, PyArray2<f64>>)>> {
    Ok(
        publication_core(returns.as_array(), known.as_array(), stamp)?
            .map(|(late, pending)| (late.into_pyarray(py), pending.into_pyarray(py))),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::array;
    #[test]
    fn calendar_only_schedule_and_execution_halt() {
        let periods = array![0, 0, 1, 1, 2, 2, 3, 3];
        let own = array![
            [true, true],
            [true, true],
            [true, false],
            [true, true],
            [true, true],
            [true, true],
            [true, true],
            [true, true]
        ];
        let removed = Array2::from_elem((8, 2), false);
        assert_eq!(
            schedule_core(periods.view(), own.view(), removed.view(), 0).unwrap(),
            vec![(1, 3, true), (3, 4, false), (5, 6, false)]
        );
        let traded = array![
            [true, true],
            [true, true],
            [false, false],
            [true, false],
            [true, true],
            [true, true],
            [true, true],
            [true, true]
        ];
        assert_eq!(
            execution_core(traded.view(), 2, 5, &[0, 1], &[0, 1]).unwrap(),
            Some((3, vec![1]))
        );
        assert_eq!(
            execution_core(traded.view(), 2, 2, &[0, 1], &[0, 1]).unwrap(),
            None
        );
    }
    #[test]
    fn own_calendar_stale_and_known_at_mask() {
        let traded = array![[true, true], [false, false], [false, false], [false, false]];
        let own = array![[true, true], [true, false], [true, true], [true, false]];
        assert_eq!(
            stale_core(traded.view(), own.view(), 3, 3).unwrap(),
            vec![0]
        );
        let returns = array![[0.1, 0.1], [f64::NAN, 0.2], [-0.2, 0.1]];
        let known = array![[3., 0.], [3., 3.], [3., f64::NAN]];
        let (late, pending) = publication_core(returns.view(), known.view(), 2.)
            .unwrap()
            .unwrap();
        assert_eq!(late, array![[true, false], [true, true], [true, false]]);
        assert!(pending[(1, 0)].is_nan());
        assert_eq!(pending[(2, 0)], 1.1 * 0.8);
        assert_eq!(pending[(2, 1)], 1.2);
    }
}

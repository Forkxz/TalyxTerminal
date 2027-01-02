//! Allocation temporal numerical preparation. Original Python owns calendar
//! groups, complete-period cutoff and the authoritative settlement timestamps.
//! These kernels neither derive provider dates nor fetch market information.
use numpy::{
    ndarray::{Array1, Array2, ArrayView1, ArrayView2},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};

fn period_returns_core(
    values: ArrayView2<'_, f64>,
    codes: ArrayView1<'_, i64>,
    completed: usize,
) -> PyResult<Array2<f64>> {
    let (rows, cols) = values.dim();
    if codes.len() != rows
        || completed > rows
        || codes.iter().any(|&x| x < 0 || x as usize > completed)
    {
        return Err(PyValueError::new_err(
            "Complete-period rows and original grouped codes must align",
        ));
    }
    // Pandas groupby.last takes the last *non-missing* value, not the
    // final physical bar; an all-missing group remains NaN.
    let mut close = Array2::from_elem((completed, cols), f64::NAN);
    for i in 0..rows {
        let g = codes[i] as usize;
        if g == completed {
            continue;
        } // the original caller excluded one trailing incomplete group
        for j in 0..cols {
            let v = values[(i, j)];
            if !v.is_nan() {
                close[(g, j)] = v;
            }
        }
    }
    let mut out = Array2::from_elem((completed.saturating_sub(1), cols), f64::NAN);
    if completed < 2 {
        return Ok(out);
    }
    for j in 0..cols {
        let mut prior = close[(0, j)];
        for i in 1..completed {
            let current = close[(i, j)];
            // Current missing group remains missing; only the denominator
            // uses the original prior forward-filled last valid close.
            out[(i - 1, j)] = current / prior - 1.;
            if !current.is_nan() {
                prior = current;
            }
        }
    }
    Ok(out)
}
#[pyfunction]
pub fn period_close_returns<'py>(
    py: Python<'py>,
    values: PyReadonlyArray2<'_, f64>,
    codes: PyReadonlyArray1<'_, i64>,
    completed: usize,
) -> PyResult<Bound<'py, PyArray2<f64>>> {
    Ok(period_returns_core(values.as_array(), codes.as_array(), completed)?.into_pyarray(py))
}

fn funding_core(
    closes: ArrayView1<'_, i64>,
    times: ArrayView1<'_, i64>,
    rates: ArrayView1<'_, f64>,
) -> PyResult<Array1<f64>> {
    if times.len() != rates.len() || rates.iter().any(|x| !x.is_finite()) {
        return Err(PyValueError::new_err(
            "Funding events must have aligned original finite rates",
        ));
    }
    let times = times.to_vec();
    if !times.windows(2).all(|t| t[0] <= t[1]) {
        return Err(PyValueError::new_err(
            "Original funding events must be sorted by settlement time",
        ));
    }
    let mut out = Array1::zeros(closes.len().saturating_sub(1));
    if closes.len() < 2 {
        return Ok(out);
    }
    let mut prefix = Vec::with_capacity(rates.len().saturating_add(1));
    prefix.push(0.);
    for v in rates.iter() {
        prefix.push(prefix.last().copied().unwrap() + v);
    }
    let mut prev = closes[0];
    for i in 1..closes.len() {
        let cur = prev.max(closes[i]); // original maximum.accumulate
                                       // Match searchsorted(side="right") at both boundaries, including
                                       // every same-timestamp event at current close, excluding prior close.
        let lo = times.partition_point(|&t| t <= prev);
        let hi = times.partition_point(|&t| t <= cur).max(lo);
        out[i - 1] = prefix[hi] - prefix[lo];
        prev = cur;
    }
    Ok(out)
}
#[pyfunction]
pub fn funding_intervals<'py>(
    py: Python<'py>,
    closes: PyReadonlyArray1<'_, i64>,
    times: PyReadonlyArray1<'_, i64>,
    rates: PyReadonlyArray1<'_, f64>,
) -> PyResult<Bound<'py, PyArray1<f64>>> {
    Ok(funding_core(closes.as_array(), times.as_array(), rates.as_array())?.into_pyarray(py))
}

#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::array;
    #[test]
    fn last_nonmissing_and_causal_funding_edges() {
        let v = array![
            [10., f64::NAN],
            [f64::NAN, 2.],
            [f64::NAN, 4.],
            [20., f64::NAN],
            [25., 8.]
        ];
        let codes = array![0, 0, 1, 2, 3];
        let result = period_returns_core(v.view(), codes.view(), 3).unwrap();
        assert!(result[(0, 0)].is_nan());
        assert_eq!(result[(0, 1)], 1.);
        assert_eq!(result[(1, 0)], 1.);
        assert!(result[(1, 1)].is_nan());
        let closes = array![10, 20, 18, 30];
        let times = array![10, 12, 20, 20, 21, 30, 31];
        let rates = array![1., 2., 3., 4., 5., 6., 7.];
        assert_eq!(
            funding_core(closes.view(), times.view(), rates.view()).unwrap(),
            array![9., 0., 11.]
        );
    }
}

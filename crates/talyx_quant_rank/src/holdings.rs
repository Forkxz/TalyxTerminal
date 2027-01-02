//! Native signed portfolio holding recurrence. The original Python wrapper
//! supplies aligned calendar fractions, cash rates, and borrow eligibility.
//! No market I/O, optimizer, broker, or execution state enters this kernel.
use super::sum;
use numpy::{
    ndarray::{Array1, Array2, ArrayView1, ArrayView2},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};

struct Held {
    opening: Array2<f64>,
    gross: Array1<f64>,
    closing: Array1<f64>,
    borrow: Array1<f64>,
    margin: Array1<f64>,
}

// Retain the original NumPy routine for extreme or near-exhausted portfolios.
// In particular, a different last-bit dot reduction must not change whether
// a capital-exhaustion or zero-denominator branch is taken.
fn reliable(x: f64) -> bool {
    x.is_finite() && x.abs() <= 1e100
}
fn hold_rows_core(
    weights: ArrayView1<'_, f64>,
    rows: ArrayView2<'_, f64>,
    cash: ArrayView1<'_, f64>,
    annual_borrow: f64,
    annual_margin: f64,
    eligible: ArrayView1<'_, f64>,
    years: ArrayView1<'_, f64>,
) -> Option<Held> {
    if ![annual_borrow, annual_margin].into_iter().all(reliable)
        || !weights
            .iter()
            .chain(rows.iter())
            .chain(cash.iter())
            .chain(eligible.iter())
            .chain(years.iter())
            .copied()
            .all(reliable)
    {
        return None;
    }
    let (n, m) = rows.dim();
    let mut held = weights.to_vec();
    let mut opening = Array2::zeros((n, m));
    let mut gross = Array1::zeros(n);
    let mut borrow = Array1::zeros(n);
    let mut margin = Array1::zeros(n);
    let mut longs = vec![0.; m];
    let mut products = vec![0.; m];
    for i in 0..n {
        for j in 0..m {
            opening[(i, j)] = held[j];
            longs[j] = held[j].max(0.);
        }
        let idle = (1. - sum(&longs)).max(0.);
        if annual_borrow > 0. {
            for j in 0..m {
                products[j] = (-held[j]).max(0.) * eligible[j];
            }
            borrow[i] = (sum(&products) * annual_borrow) * years[i];
        }
        if annual_margin > 0. {
            for j in 0..m {
                products[j] = longs[j] * eligible[j];
            }
            margin[i] = ((sum(&products) - 1.).max(0.) * annual_margin) * years[i];
        }
        for j in 0..m {
            products[j] = held[j] * rows[(i, j)];
        }
        let r = ((sum(&products) + idle * cash[i]) - borrow[i]) - margin[i];
        if !reliable(r) || !reliable(borrow[i]) || !reliable(margin[i]) || (1. + r) <= 1e-8 {
            return None;
        }
        gross[i] = r;
        for j in 0..m {
            held[j] = (held[j] * (1. + rows[(i, j)])) / (1. + r);
            if !reliable(held[j]) {
                return None;
            }
        }
    }
    Some(Held {
        opening,
        gross,
        closing: Array1::from_vec(held),
        borrow,
        margin,
    })
}

#[allow(clippy::type_complexity)]
#[pyfunction]
pub fn hold_rows<'py>(
    py: Python<'py>,
    weights: PyReadonlyArray1<'_, f64>,
    rows: PyReadonlyArray2<'_, f64>,
    cash: PyReadonlyArray1<'_, f64>,
    annual_borrow: f64,
    annual_margin: f64,
    eligible: PyReadonlyArray1<'_, f64>,
    years: PyReadonlyArray1<'_, f64>,
) -> PyResult<
    Option<(
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray1<f64>>,
        Bound<'py, PyArray1<f64>>,
        Bound<'py, PyArray1<f64>>,
        Bound<'py, PyArray1<f64>>,
    )>,
> {
    let (n, m) = rows.as_array().dim();
    if weights.as_array().len() != m
        || eligible.as_array().len() != m
        || cash.as_array().len() != n
        || years.as_array().len() != n
    {
        return Err(PyValueError::new_err(
            "Portfolio holding arrays must have the original aligned shape",
        ));
    }
    Ok(hold_rows_core(
        weights.as_array(),
        rows.as_array(),
        cash.as_array(),
        annual_borrow,
        annual_margin,
        eligible.as_array(),
        years.as_array(),
    )
    .map(|result| {
        (
            result.opening.into_pyarray(py),
            result.gross.into_pyarray(py),
            result.closing.into_pyarray(py),
            result.borrow.into_pyarray(py),
            result.margin.into_pyarray(py),
        )
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::{array, Array2};
    #[test]
    fn signed_cash_borrow_margin_and_near_exhaustion() {
        let w = array![1.2, -0.3];
        let r = array![[0.01, 0.02], [0.0, -0.01]];
        let cash = array![0.001, 0.001];
        let eligible = array![1., 1.];
        let years = array![0.01, 0.01];
        let out = hold_rows_core(
            w.view(),
            r.view(),
            cash.view(),
            0.1,
            0.2,
            eligible.view(),
            years.view(),
        )
        .unwrap();
        assert!((out.borrow[0] - 0.0003).abs() < 1e-15);
        assert!((out.margin[0] - 0.0004).abs() < 1e-15);
        assert!((out.gross[0] - 0.0053).abs() < 1e-15);
        assert_eq!(out.opening.row(0), w.view());
        let disaster = array![[-1.0]];
        let one = array![1.];
        let zero = array![0.];
        assert!(hold_rows_core(
            one.view(),
            disaster.view(),
            zero.view(),
            0.,
            0.,
            one.view(),
            zero.view()
        )
        .is_none());
        let empty = Array2::zeros((0, 2));
        let empty1 = Array1::zeros(0);
        assert_eq!(
            hold_rows_core(
                w.view(),
                empty.view(),
                empty1.view(),
                0.,
                0.,
                eligible.view(),
                empty1.view()
            )
            .unwrap()
            .closing,
            w
        );
    }
}

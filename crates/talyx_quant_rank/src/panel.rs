//! Native Signal panel economic prices, own-calendar scheduling and economic labels.
//! Calendar, market facts, FX and adjustment factors are authoritative input arrays.
//! No calendar derivation, provider I/O or order matching belongs in this domain.
use numpy::{
    ndarray::{Array1, Array2, ArrayView2},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};

fn shape_error() -> PyErr {
    PyValueError::new_err("Signal panel arrays must have the original common shape")
}
fn validate<T>(shape: (usize, usize), a: ArrayView2<'_, T>) -> PyResult<()> {
    if a.dim() != shape {
        Err(shape_error())
    } else {
        Ok(())
    }
}
fn nan_to_num(x: f64) -> f64 {
    if x.is_nan() {
        0.
    } else if x == f64::INFINITY {
        f64::MAX
    } else if x == f64::NEG_INFINITY {
        -f64::MAX
    } else {
        x
    }
}
#[allow(clippy::type_complexity)]
#[pyfunction]
pub fn economic_prices<'py>(
    py: Python<'py>,
    raw_close: PyReadonlyArray2<'_, f64>,
    raw_open: PyReadonlyArray2<'_, f64>,
    mp: PyReadonlyArray2<'_, f64>,
    mv: PyReadonlyArray2<'_, f64>,
    fx: PyReadonlyArray2<'_, f64>,
) -> PyResult<(
    Bound<'py, PyArray2<f64>>,
    Bound<'py, PyArray2<f64>>,
    Bound<'py, PyArray2<f64>>,
    Bound<'py, PyArray2<f64>>,
)> {
    let rc = raw_close.as_array();
    let ro = raw_open.as_array();
    let mp = mp.as_array();
    let mv = mv.as_array();
    let fx = fx.as_array();
    let shape = rc.dim();
    for a in [ro, mp, mv, fx] {
        validate(shape, a)?
    }
    let (rows, cols) = shape;
    let mut close = Array2::zeros(shape);
    let mut opened = Array2::zeros(shape);
    let mut cash = Array2::zeros(shape);
    let mut held = Array2::zeros(shape);
    if rows > 0 {
        for j in 0..cols {
            let baseline = mv[(0, j)];
            let mut held_local = f64::NAN;
            let mut cumulative = 0.;
            for i in 0..rows {
                let units = mv[(i, j)] / baseline;
                let local = rc[(i, j)] * units;
                let dividend = if i == 0 {
                    0.
                } else {
                    nan_to_num(held_local)
                        * (1. - (mp[(i - 1, j)] / mp[(i, j)]) * (mv[(i, j)] / mv[(i - 1, j)]))
                };
                if !local.is_nan() {
                    held_local = local
                }
                let currency = fx[(i, j)];
                close[(i, j)] = local * currency;
                opened[(i, j)] = (ro[(i, j)] * units) * currency;
                let cash_base = dividend * currency;
                cumulative = if i == 0 {
                    cash_base
                } else {
                    cumulative + cash_base
                };
                cash[(i, j)] = cumulative;
                held[(i, j)] = held_local * currency;
            }
        }
    }
    Ok((
        close.into_pyarray(py),
        opened.into_pyarray(py),
        cash.into_pyarray(py),
        held.into_pyarray(py),
    ))
}

#[pyfunction]
pub fn trade_schedule<'py>(
    py: Python<'py>,
    active: PyReadonlyArray2<'_, bool>,
    physical: PyReadonlyArray2<'_, i64>,
    decision: PyReadonlyArray1<'_, i64>,
    lag: usize,
    holding: usize,
) -> PyResult<(Bound<'py, PyArray2<i64>>, Bound<'py, PyArray2<i64>>)> {
    let active = active.as_array();
    let p = physical.as_array();
    let decision = decision.as_array();
    let shape = active.dim();
    let (rows, cols) = shape;
    validate(shape, p)?;
    if decision.len() != rows || rows > i64::MAX as usize {
        return Err(shape_error());
    }
    let mut entry = Array2::from_elem(shape, rows as i64);
    let mut exit = entry.clone();
    for j in 0..cols {
        let indices: Vec<usize> = (0..rows).filter(|&i| active[(i, j)]).collect();
        let mut times = Vec::with_capacity(indices.len());
        let mut last = i64::MIN;
        for &i in &indices {
            last = last.max(p[(i, j)]);
            times.push(last)
        }
        for i in 0..rows {
            let earliest = times.partition_point(|&at| at < decision[i]);
            let first = indices
                .partition_point(|&ind| ind < i)
                .saturating_add(lag)
                .max(earliest);
            let stop = first.saturating_add(holding);
            entry[(i, j)] = indices.get(first).copied().unwrap_or(rows) as i64;
            exit[(i, j)] = indices.get(stop).copied().unwrap_or(rows) as i64;
        }
    }
    Ok((entry.into_pyarray(py), exit.into_pyarray(py)))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[pyfunction]
pub fn forward_labels<'py>(
    py: Python<'py>,
    prices: PyReadonlyArray2<'_, f64>,
    close: PyReadonlyArray2<'_, f64>,
    cash: PyReadonlyArray2<'_, f64>,
    held: PyReadonlyArray2<'_, f64>,
    raw_vol: PyReadonlyArray2<'_, f64>,
    vol_bearing: PyReadonlyArray1<'_, bool>,
    member: PyReadonlyArray2<'_, bool>,
    first: PyReadonlyArray2<'_, i64>,
    last: PyReadonlyArray2<'_, i64>,
    physical: PyReadonlyArray2<'_, i64>,
    close_times: PyReadonlyArray1<'_, i64>,
    delisted_at: PyReadonlyArray1<'_, i64>,
    delisted_bar: PyReadonlyArray1<'_, i64>,
    next_open: bool,
) -> PyResult<(
    Bound<'py, PyArray2<f64>>,
    Bound<'py, PyArray1<i64>>,
    Bound<'py, PyArray1<i64>>,
)> {
    let prices = prices.as_array();
    let close = close.as_array();
    let cash = cash.as_array();
    let held = held.as_array();
    let raw_vol = raw_vol.as_array();
    let vol_bearing = vol_bearing.as_array();
    let member = member.as_array();
    let first = first.as_array();
    let last = last.as_array();
    let physical = physical.as_array();
    let close_times = close_times.as_array();
    let delisted_at = delisted_at.as_array();
    let delisted_bar = delisted_bar.as_array();
    let shape = prices.dim();
    let (rows, cols) = shape;
    for a in [close, cash, held, raw_vol] {
        validate(shape, a)?
    }
    validate(shape, member)?;
    for a in [first, last, physical] {
        validate(shape, a)?
    }
    if close_times.len() != rows
        || vol_bearing.len() != cols
        || delisted_at.len() != cols
        || delisted_bar.len() != cols
        || cols == 0
        || rows > i64::MAX as usize
    {
        return Err(shape_error());
    }
    let mut labels = Array2::from_elem(shape, f64::NAN);
    let mut stamps = Array1::from_elem(rows, -1_i64);
    if rows > 0 {
        for j in 0..cols {
            let vol_ok =
                |i: usize| !vol_bearing[j] || (raw_vol[(i, j)].is_finite() && raw_vol[(i, j)] > 0.);
            let delist = delisted_bar[j];
            if delist >= rows as i64 {
                return Err(PyValueError::new_err(
                    "Delisting index outside original panel",
                ));
            }
            for i in 0..rows {
                let start = first[(i, j)];
                let stop = last[(i, j)];
                if start < 0 || stop < 0 || start > rows as i64 || stop > rows as i64 {
                    return Err(PyValueError::new_err(
                        "Scheduled index outside original panel",
                    ));
                }
                let a = (start as usize).min(rows - 1);
                let mut b = (stop as usize).min(rows - 1);
                let mut end_price = if next_open {
                    prices[(b, j)]
                } else {
                    held[(b, j)]
                };
                let mut realized = if next_open {
                    physical[(b, j)]
                } else {
                    close_times[b]
                };
                let mut mature = stop < rows as i64;
                let mut early = false;
                if delist >= 0 {
                    let before = physical[(a, j)] < delisted_at[j];
                    early = before && (!mature || delisted_at[j] <= realized);
                    if early {
                        b = delist as usize;
                        end_price = close[(b, j)];
                        realized = delisted_at[j];
                    }
                    mature = (mature || early) && before;
                }
                let tradable = !next_open || (vol_ok(a) && (vol_ok(b) || early));
                if member[(i, j)]
                    && start < rows as i64
                    && mature
                    && tradable
                    && prices[(a, j)] > 0.
                    && end_price.is_finite()
                {
                    labels[(i, j)] =
                        (end_price + cash[(b, j)] - cash[(a, j)]) / prices[(a, j)] - 1.;
                    stamps[i] = stamps[i].max(realized);
                }
            }
        }
    }
    for s in &mut stamps {
        if *s < 0 {
            *s = i64::MAX
        }
    }
    Ok((
        labels.into_pyarray(py),
        close_times.to_owned().into_pyarray(py),
        stamps.into_pyarray(py),
    ))
}

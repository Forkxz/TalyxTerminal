//! Native time-series split planning, ordered fold rows, and training-only
//! robust preprocessing. The original Python panel, labels, external models
//! and report/window ownership remain authoritative; no model executes here.
use numpy::{
    ndarray::{Array1, Array2, ArrayView1, ArrayView2, ArrayView3},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1, PyReadonlyArray2, PyReadonlyArray3,
};
use pyo3::{exceptions::PyValueError, prelude::*};

type Indices = (Vec<i64>, Vec<i64>, Vec<i64>);

fn split_core(
    dec: ArrayView1<'_, i64>,
    settlement: ArrayView1<'_, i64>,
    train: usize,
    val: usize,
    test: usize,
    step: usize,
    expanding: bool,
) -> PyResult<Vec<Indices>> {
    let t = dec.len();
    if settlement.len() != t || train < 5 || test < 1 || step < 1 {
        return Err(PyValueError::new_err(
            "Original rolling split dimensions or sizes invalid",
        ));
    }
    let mut result = Vec::new();
    let mut start = train.saturating_add(val);
    while start < t {
        let end = start.saturating_add(test).min(t);
        let first = dec[start];
        let selected: Vec<i64> = (0..start)
            .filter(|&i| settlement[i] <= first)
            .map(|i| i as i64)
            .collect();
        if val > 0 && selected.len() < val {
            start = start.saturating_add(if result.is_empty() { 1 } else { step });
            continue;
        }
        let validation = if val > 0 {
            selected[selected.len() - val..].to_vec()
        } else {
            Vec::new()
        };
        let upper = validation.first().map_or(start, |i| *i as usize);
        let cutoff = dec[upper];
        let mut training: Vec<i64> = (0..upper)
            .filter(|&i| settlement[i] <= cutoff)
            .map(|i| i as i64)
            .collect();
        if training.len() < train {
            start = start.saturating_add(if result.is_empty() { 1 } else { step });
            continue;
        }
        if !expanding {
            training = training.split_off(training.len() - train);
        }
        result.push((
            training,
            validation,
            (start..end).map(|i| i as i64).collect(),
        ));
        start = start.saturating_add(step);
    }
    Ok(result)
}
#[pyfunction]
pub fn rolling_ml_splits(
    decision: PyReadonlyArray1<'_, i64>,
    settlement: PyReadonlyArray1<'_, i64>,
    train: usize,
    val: usize,
    test: usize,
    step: usize,
    expanding: bool,
) -> PyResult<Vec<Indices>> {
    split_core(
        decision.as_array(),
        settlement.as_array(),
        train,
        val,
        test,
        step,
        expanding,
    )
}

fn median(values: &mut [f64]) -> f64 {
    // NumPy median of finite float64 values with a two-element even mean.
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    if n % 2 == 1 {
        0. + values[n / 2]
    } else {
        ((0. + values[n / 2 - 1]) + values[n / 2]) / 2.
    }
}
fn fit_core(train: ArrayView2<'_, f64>) -> Option<(Array1<f64>, Array1<f64>)> {
    if train.iter().any(|v| v.is_finite() && v.abs() > 1e100) {
        return None;
    }
    let (_, f) = train.dim();
    let mut meds = Array1::zeros(f);
    let mut scales = Array1::ones(f);
    for col in 0..f {
        let mut valid: Vec<f64> = train
            .column(col)
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .collect();
        if valid.is_empty() {
            continue;
        }
        // np.median() partitions a temporary; keep original sample order for
        // the exact contiguous sum used by the standard-deviation fallback.
        let m = median(&mut valid.clone());
        let mad = median(&mut valid.iter().map(|v| (v - m).abs()).collect::<Vec<_>>()) * 1.4826;
        let n = valid.len();
        let near = |v: f64| {
            (v - 1e-12).abs() <= 8. * f64::EPSILON * (n as f64).max(1.) * v.abs().max(1e-12)
        };
        if near(mad) {
            return None;
        }
        let sd = if mad > 1e-12 {
            mad
        } else {
            let mu = super::sum(&valid) / valid.len() as f64;
            for v in &mut valid {
                let delta = *v - mu;
                *v = delta * delta;
            }
            (super::sum(&valid) / valid.len() as f64).sqrt()
        };
        if !m.is_finite() || !sd.is_finite() || near(sd) {
            return None;
        }
        meds[col] = m;
        scales[col] = if sd > 1e-12 { sd } else { 1. };
    }
    Some((meds, scales))
}
#[pyfunction]
pub fn ml_fit_preprocessor<'py>(
    py: Python<'py>,
    train: PyReadonlyArray2<'_, f64>,
) -> Option<(Bound<'py, PyArray1<f64>>, Bound<'py, PyArray1<f64>>)> {
    fit_core(train.as_array()).map(|(m, s)| (m.into_pyarray(py), s.into_pyarray(py)))
}
#[pyfunction]
pub fn ml_transform<'py>(
    py: Python<'py>,
    values: PyReadonlyArray2<'_, f64>,
    medians: PyReadonlyArray1<'_, f64>,
    scales: PyReadonlyArray1<'_, f64>,
) -> PyResult<Option<Bound<'py, PyArray2<f64>>>> {
    let x = values.as_array();
    let med = medians.as_array();
    let scl = scales.as_array();
    let (rows, cols) = x.dim();
    if med.len() != cols || scl.len() != cols {
        return Err(PyValueError::new_err(
            "Training scaler and features must align",
        ));
    }
    if med.iter().any(|v| !v.is_finite() || v.abs() > 1e100)
        || scl.iter().any(|v| !v.is_finite() || *v <= 0.)
        || x.iter().any(|v| v.is_finite() && v.abs() > 1e100)
    {
        return Ok(None);
    }
    let mut out = Array2::zeros((rows, cols));
    for i in 0..rows {
        for j in 0..cols {
            let v = if x[(i, j)].is_finite() {
                x[(i, j)]
            } else {
                med[j]
            };
            out[(i, j)] = ((v - med[j]) / scl[j]).clamp(-10., 10.);
        }
    }
    Ok(Some(out.into_pyarray(py)))
}

fn gather_core(
    tensor: ArrayView3<'_, f64>,
    labels: ArrayView2<'_, f64>,
    mask: ArrayView2<'_, bool>,
    bars: ArrayView1<'_, i64>,
) -> PyResult<(Array2<f64>, Array1<f64>)> {
    let (t, n, f) = tensor.dim();
    if labels.dim() != (t, n)
        || mask.dim() != (t, n)
        || bars.iter().any(|&b| b < 0 || b as usize >= t)
    {
        return Err(PyValueError::new_err(
            "Original ML bars, feature, label and mask axes must align",
        ));
    }
    let count = bars
        .iter()
        .map(|&b| mask.row(b as usize).iter().filter(|&&v| v).count())
        .sum();
    let mut features = Array2::zeros((count, f));
    let mut target = Array1::zeros(count);
    let mut row = 0;
    for &b in bars.iter() {
        let bar = b as usize;
        for j in 0..n {
            if mask[(bar, j)] {
                target[row] = labels[(bar, j)];
                for l in 0..f {
                    features[(row, l)] = tensor[(bar, j, l)];
                }
                row += 1;
            }
        }
    }
    Ok((features, target))
}
#[pyfunction]
pub fn ml_fold_rows<'py>(
    py: Python<'py>,
    tensor: PyReadonlyArray3<'_, f64>,
    labels: PyReadonlyArray2<'_, f64>,
    mask: PyReadonlyArray2<'_, bool>,
    bars: PyReadonlyArray1<'_, i64>,
) -> PyResult<(Bound<'py, PyArray2<f64>>, Bound<'py, PyArray1<f64>>)> {
    let (x, y) = gather_core(
        tensor.as_array(),
        labels.as_array(),
        mask.as_array(),
        bars.as_array(),
    )?;
    Ok((x.into_pyarray(py), y.into_pyarray(py)))
}
#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::{array, Array3};
    #[test]
    fn exact_rolling_timestamp_purge_and_overlap() {
        let dec = Array1::from_iter(0..20);
        let stl = &dec + 2;
        let splits = split_core(dec.view(), stl.view(), 5, 2, 4, 3, false).unwrap();
        assert_eq!(
            splits[0],
            (vec![0, 1, 2, 3, 4], vec![6, 7], vec![9, 10, 11, 12])
        );
        assert_eq!(splits[1].2, vec![12, 13, 14, 15]);
        assert_eq!(splits[1].0.len(), 5);
        let expanding = split_core(dec.view(), stl.view(), 5, 2, 4, 3, true).unwrap();
        assert!(expanding[1].0.len() > 5);
    }
    #[test]
    fn original_fold_row_order_and_empty_features() {
        let tensor = Array3::from_shape_fn((3, 2, 2), |(i, j, k)| (i * 4 + j * 2 + k) as f64);
        let y = array![[1., 2.], [3., 4.], [5., 6.]];
        let mask = array![[true, false], [true, true], [false, true]];
        let bars = array![2, 0, 1];
        let (x, target) = gather_core(tensor.view(), y.view(), mask.view(), bars.view()).unwrap();
        assert_eq!(x, array![[10., 11.], [0., 1.], [4., 5.], [6., 7.]]);
        assert_eq!(target, array![6., 1., 3., 4.]);
        let (m, s) = fit_core(array![[1., f64::NAN], [3., f64::NAN]].view()).unwrap();
        assert_eq!(m, array![2., 0.]);
        assert_eq!(s, array![1.4826, 1.]);
    }
}

//! Multi-factor rolling settled IC/ICIR weights and partial-missing assembly.
//! The original Python panel computes calendars, cleaned factors and Rank ICs;
//! this domain consumes those exact inputs, never accesses market providers.
use numpy::{
    ndarray::{Array2, ArrayView1, ArrayView2, ArrayView3},
    IntoPyArray, PyArray2, PyReadonlyArray1, PyReadonlyArray2, PyReadonlyArray3,
};
use pyo3::{exceptions::PyValueError, prelude::*};

const THRESHOLD: f64 = 1e-12;
// A conservative guard for rare comparison-boundary ambiguity; original
// NumPy remains authoritative for the complete operation in those cases.
fn close_to(value: f64, threshold: f64, count: usize) -> bool {
    (value - threshold).abs()
        <= 8. * f64::EPSILON * (count as f64).max(1.) * value.abs().max(threshold.abs()).max(1e-12)
}

#[allow(clippy::too_many_arguments)]
fn combine_core(
    factors: ArrayView3<'_, f64>,
    ics: ArrayView2<'_, f64>,
    eligible: ArrayView2<'_, bool>,
    close: ArrayView1<'_, i64>,
    settlement: Option<ArrayView1<'_, i64>>,
    lag: usize,
    window: usize,
    min_days: usize,
    weighting: &str,
    negative: &str,
    coverage: f64,
) -> PyResult<Option<(Array2<f64>, Array2<f64>)>> {
    let (k, t, n) = factors.dim();
    if k == 0
        || ics.dim() != (t, k)
        || eligible.dim() != (t, n)
        || close.len() != t
        || settlement.as_ref().is_some_and(|s| s.len() != t)
        || lag == 0
        || window < 2
        || min_days == 0
        || !matches!(weighting, "equal" | "rolling_ic" | "rolling_icir")
        || !matches!(negative, "allow_flip" | "clip_zero")
    {
        return Err(PyValueError::new_err(
            "Multi-factor inputs and original settled-time axes must align",
        ));
    }
    if !coverage.is_finite() || !(0. ..=1.).contains(&coverage) {
        return Ok(None);
    }
    // Unusual finite magnitudes have potential overflow or underflow in the
    // original reductions. Avoid changing those rare numerical semantics.
    if factors.iter().any(|v| v.is_finite() && v.abs() > 1e100)
        || ics.iter().any(|v| v.is_finite() && v.abs() > 1.0000000001)
    {
        return Ok(None);
    }
    let mut weights = Array2::from_elem((t, k), f64::NAN);
    if weighting == "equal" {
        weights.fill(1. / k as f64);
    } else {
        for bar in lag..t {
            let end = bar - lag;
            let start = (end + 1).saturating_sub(window);
            let mut raw = vec![f64::NAN; k];
            for factor in 0..k {
                let hist: Vec<f64> = (start..=end)
                    .filter_map(|s| {
                        let value = ics[(s, factor)];
                        (settlement
                            .as_ref()
                            .is_none_or(|times| times[s] <= close[bar])
                            && value.is_finite())
                        .then_some(value)
                    })
                    .collect();
                if hist.len() < min_days {
                    continue;
                }
                let mean = super::sum(&hist) / hist.len() as f64;
                let mut score = mean;
                if weighting == "rolling_icir" {
                    let sd = if hist.len() < 2 {
                        0.
                    } else {
                        let sq: Vec<f64> = hist
                            .iter()
                            .map(|v| {
                                let delta = *v - mean;
                                delta * delta
                            })
                            .collect();
                        (super::sum(&sq) / (hist.len() - 1) as f64).sqrt()
                    };
                    if close_to(sd, THRESHOLD, hist.len()) {
                        return Ok(None);
                    }
                    if sd <= THRESHOLD {
                        continue;
                    }
                    score /= sd;
                }
                if !score.is_finite() {
                    continue;
                }
                if negative == "clip_zero" {
                    score = score.max(0.);
                }
                raw[factor] = score;
            }
            let abs: Vec<f64> = raw
                .iter()
                .filter(|v| v.is_finite())
                .map(|v| v.abs())
                .collect();
            let denom = if abs.is_empty() { 0. } else { super::sum(&abs) };
            if close_to(denom, THRESHOLD, k) {
                return Ok(None);
            }
            if denom > THRESHOLD {
                for i in 0..k {
                    if raw[i].is_finite() {
                        weights[(bar, i)] = raw[i] / denom;
                    }
                }
            }
        }
    }
    let mut combined = Array2::from_elem((t, n), f64::NAN);
    let boundary = coverage - THRESHOLD;
    for bar in 0..t {
        if !weights.row(bar).iter().any(|w| w.is_finite()) {
            continue;
        }
        for j in 0..n {
            if !eligible[(bar, j)] {
                continue;
            }
            let mut cov = vec![0.; k];
            let mut num = vec![0.; k];
            for i in 0..k {
                let weight = weights[(bar, i)];
                let val = factors[(i, bar, j)];
                if weight.is_finite() && val.is_finite() {
                    cov[i] = weight.abs();
                    num[i] = weight * val;
                }
            }
            // Original np.where creates contiguous (K,N) arrays. Its axis-0
            // reductions use serial accumulation unless the axis is contiguous.
            let reduce = |xs: &[f64]| {
                if n == 1 {
                    super::sum(xs)
                } else {
                    xs.iter().fold(0., |a, b| a + b)
                }
            };
            let c = reduce(&cov);
            if close_to(c, boundary, k) {
                return Ok(None);
            }
            if c > 0. && c >= boundary {
                let value = reduce(&num) / c;
                if !value.is_finite() {
                    return Ok(None);
                }
                combined[(bar, j)] = value;
            }
        }
    }
    Ok(Some((weights, combined)))
}

#[pyfunction(signature=(factors,daily_ics,eligible,close,settlement,lag,window,min_days,weighting,negative,coverage))]
#[allow(clippy::too_many_arguments)]
pub fn combine_factors<'py>(
    py: Python<'py>,
    factors: PyReadonlyArray3<'_, f64>,
    daily_ics: PyReadonlyArray2<'_, f64>,
    eligible: PyReadonlyArray2<'_, bool>,
    close: PyReadonlyArray1<'_, i64>,
    settlement: Option<PyReadonlyArray1<'_, i64>>,
    lag: usize,
    window: usize,
    min_days: usize,
    weighting: &str,
    negative: &str,
    coverage: f64,
) -> PyResult<Option<(Bound<'py, PyArray2<f64>>, Bound<'py, PyArray2<f64>>)>> {
    let result = combine_core(
        factors.as_array(),
        daily_ics.as_array(),
        eligible.as_array(),
        close.as_array(),
        settlement.as_ref().map(|x| x.as_array()),
        lag,
        window,
        min_days,
        weighting,
        negative,
        coverage,
    )?;
    Ok(result.map(|(w, c)| (w.into_pyarray(py), c.into_pyarray(py))))
}
#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::{array, Array3};
    #[test]
    fn strict_lag_settlement_and_partial_missing() {
        let mut f = Array3::from_elem((2, 4, 2), 2.);
        f[(1, 3, 1)] = f64::NAN;
        let ic = array![[0.8, -0.4], [0.2, -0.2], [0.8, 0.5], [1., 1.]];
        let eligibility = Array2::from_elem((4, 2), true);
        let close = array![0, 1, 2, 3];
        let settle = array![3, 1, 2, 3];
        let (w, c) = combine_core(
            f.view(),
            ic.view(),
            eligibility.view(),
            close.view(),
            Some(settle.view()),
            1,
            2,
            1,
            "rolling_ic",
            "allow_flip",
            0.7,
        )
        .unwrap()
        .unwrap();
        assert!(w[(0, 0)].is_nan() && w[(1, 0)].is_nan());
        assert!((w[(2, 0)] - 0.5).abs() < 1e-12);
        assert!((w[(3, 0)] - 0.5 / 0.65).abs() < 1e-12);
        assert_eq!(c[(3, 1)], 2.);
    }
}

//! Alpha158 structural price features. Original feature ordering, price/NaN
//! semantics, warm-up and rolling windows; original external rolling moment,
//! OLS and correlation kernels remain the caller's compatibility boundary.
use numpy::{
    ndarray::{Array2, ArrayView2},
    IntoPyArray, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*, types::PyDict};

const EPS: f64 = 1e-12;
const WINDOWS: [usize; 5] = [5, 10, 20, 30, 60];
const BASE: [&str; 12] = [
    "KMID", "KLEN", "KMID2", "KUP", "KUP2", "KLOW", "KLOW2", "KSFT", "KSFT2", "OPEN0", "HIGH0",
    "LOW0",
];
const ROLL: [&str; 10] = [
    "ROC", "MAX", "MIN", "QTLU", "QTLD", "RANK", "RSV", "IMAX", "IMIN", "IMXD",
];
const COUNT: usize = 62;

fn names() -> Vec<String> {
    let mut out: Vec<String> = BASE.iter().map(|v| (*v).to_owned()).collect();
    for d in WINDOWS {
        for op in ROLL {
            out.push(format!("{op}{d}"));
        }
    }
    out
}
fn put(out: &mut [Option<Array2<f64>>], k: usize, i: usize, j: usize, v: f64) {
    if let Some(arr) = out[k].as_mut() {
        arr[(i, j)] = if v.is_finite() { v } else { f64::NAN };
    }
}
// NumPy maximum/minimum propagate NaN and choose the second value on a tie.
fn maximum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}
fn minimum(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

fn quantile(sorted: &[f64], q: f64, warm: bool) -> f64 {
    if sorted.is_empty() {
        return f64::NAN;
    }
    let pos = q * (sorted.len() - 1) as f64;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        return sorted[lo];
    }
    let fraction = pos - lo as f64;
    let delta = sorted[hi] - sorted[lo];
    // Original warm NumPy quantile uses the two-sided _lerp; complete
    // windows use the explicit lower + fraction*delta or Pandas linear
    // rolling quantile (including missing values).
    if warm && fraction >= 0.5 {
        sorted[hi] - delta * (1. - fraction)
    } else {
        sorted[lo] + fraction * delta
    }
}
fn rank_last(values: &[f64], cur: f64, bottleneck: bool) -> f64 {
    if cur.is_nan() || values.is_empty() {
        return f64::NAN;
    }
    if values.len() == 1 {
        return 0.5;
    }
    let less = values.iter().filter(|&&v| v < cur).count() as f64;
    let equal = values.iter().filter(|&&v| v == cur).count() as f64;
    if bottleneck {
        // Original move_rank maps [-1,1] to [0,1]; keep both operations.
        let r = (2. * less + equal - 1.) / (values.len() - 1) as f64 - 1.;
        (r + 1.) * 0.5
    } else {
        // Original no-bottleneck fallback formula has a distinct roundoff.
        (less + 0.5 * (equal - 1.)) / (values.len() - 1) as f64
    }
}
fn feature_core(
    o: ArrayView2<'_, f64>,
    h: ArrayView2<'_, f64>,
    l: ArrayView2<'_, f64>,
    c: ArrayView2<'_, f64>,
    requested: &[String],
    bottleneck: bool,
) -> PyResult<Option<Vec<(String, Array2<f64>)>>> {
    let (t, n) = c.dim();
    if o.dim() != (t, n) || h.dim() != (t, n) || l.dim() != (t, n) {
        return Err(PyValueError::new_err(
            "Original Alpha158 OHLC arrays must align",
        ));
    }
    // Keep exceptional infinity/extreme/signed-zero cases in the exact
    // original libraries, whose partition/tie behavior may differ.
    fn exceptional(a: &ArrayView2<'_, f64>) -> bool {
        a.iter().any(|v| {
            v.is_infinite()
                || (v.is_finite() && v.abs() > 1e100)
                || (*v == 0. && v.is_sign_negative())
        })
    }
    if exceptional(&o) || exceptional(&h) || exceptional(&l) || exceptional(&c) {
        return Ok(None);
    }
    let known = names();
    let mut selected = vec![false; COUNT];
    for name in requested {
        let i = known
            .iter()
            .position(|v| v == name)
            .ok_or_else(|| PyValueError::new_err("Unknown native structural Alpha158 feature"))?;
        selected[i] = true;
    }
    let mut out: Vec<Option<Array2<f64>>> = selected
        .iter()
        .map(|&want| want.then(|| Array2::from_elem((t, n), f64::NAN)))
        .collect();
    if selected[..BASE.len()].iter().any(|&v| v) {
        for i in 0..t {
            for j in 0..n {
                let (open, high, low, close) = (o[(i, j)], h[(i, j)], l[(i, j)], c[(i, j)]);
                let hl = high - low + EPS;
                let ce = close + EPS;
                let oe = open + EPS;
                let maxoc = maximum(open, close);
                let minoc = minimum(open, close);
                let upper = high - maxoc;
                let lower = minoc - low;
                let shift = 2. * close - high - low;
                let values = [
                    (close - open) / oe,
                    (high - low) / oe,
                    (close - open) / hl,
                    upper / oe,
                    upper / hl,
                    lower / oe,
                    lower / hl,
                    shift / oe,
                    shift / hl,
                    open / ce,
                    high / ce,
                    low / ce,
                ];
                for (k, v) in values.into_iter().enumerate() {
                    put(&mut out, k, i, j, v);
                }
            }
        }
    }
    for (w, &d) in WINDOWS.iter().enumerate() {
        let k = BASE.len() + w * ROLL.len();
        let want = &selected[k..k + ROLL.len()];
        if !want.iter().any(|&v| v) {
            continue;
        }
        let need_high = want[1] || want[6] || want[7] || want[9];
        let need_low = want[2] || want[6] || want[8] || want[9];
        let need_values = want[3] || want[4] || want[5];
        for i in 0..t {
            let first = (i + 1).saturating_sub(d);
            for j in 0..n {
                let close = c[(i, j)];
                let ce = close + EPS;
                if want[0] && i >= d {
                    put(&mut out, k, i, j, c[(i - d, j)] / ce);
                }
                let mut high = f64::NAN;
                let mut low = f64::NAN;
                let mut high_at = 0;
                let mut low_at = 0;
                if need_high || need_low {
                    for row in first..=i {
                        if need_high {
                            let v = h[(row, j)];
                            if !v.is_nan() && (high.is_nan() || v >= high) {
                                high = v;
                                high_at = row;
                            }
                        }
                        if need_low {
                            let v = l[(row, j)];
                            if !v.is_nan() && (low.is_nan() || v <= low) {
                                low = v;
                                low_at = row;
                            }
                        }
                    }
                }
                if want[1] {
                    put(&mut out, k + 1, i, j, high / ce);
                }
                if want[2] {
                    put(&mut out, k + 2, i, j, low / ce);
                }
                if want[6] {
                    put(&mut out, k + 6, i, j, (close - low) / (high - low + EPS));
                }
                let imax = if high.is_nan() || h[(i, j)].is_nan() {
                    f64::NAN
                } else {
                    (i - high_at) as f64
                };
                let imin = if low.is_nan() || l[(i, j)].is_nan() {
                    f64::NAN
                } else {
                    (i - low_at) as f64
                };
                if want[7] {
                    put(&mut out, k + 7, i, j, imax / d as f64);
                }
                if want[8] {
                    put(&mut out, k + 8, i, j, imin / d as f64);
                }
                if want[9] {
                    put(&mut out, k + 9, i, j, (imax - imin) / d as f64);
                }
                if need_values {
                    let mut v: Vec<f64> = (first..=i)
                        .map(|row| c[(row, j)])
                        .filter(|v| !v.is_nan())
                        .collect();
                    if want[5] {
                        put(&mut out, k + 5, i, j, rank_last(&v, close, bottleneck));
                    }
                    if want[3] || want[4] {
                        v.sort_unstable_by(f64::total_cmp);
                        let warm = i < d - 1;
                        if want[3] {
                            put(&mut out, k + 3, i, j, quantile(&v, 0.8, warm) / ce);
                        }
                        if want[4] {
                            put(&mut out, k + 4, i, j, quantile(&v, 0.2, warm) / ce);
                        }
                    }
                }
            }
        }
    }
    Ok(Some(
        known
            .into_iter()
            .zip(out)
            .filter_map(|(name, array)| array.map(|v| (name, v)))
            .collect(),
    ))
}

#[pyfunction]
pub fn alpha158_structural<'py>(
    py: Python<'py>,
    open: PyReadonlyArray2<'_, f64>,
    high: PyReadonlyArray2<'_, f64>,
    low: PyReadonlyArray2<'_, f64>,
    close: PyReadonlyArray2<'_, f64>,
    requested: Vec<String>,
    bottleneck_rank: bool,
) -> PyResult<Option<Bound<'py, PyDict>>> {
    let Some(result) = feature_core(
        open.as_array(),
        high.as_array(),
        low.as_array(),
        close.as_array(),
        &requested,
        bottleneck_rank,
    )?
    else {
        return Ok(None);
    };
    let dict = PyDict::new(py);
    for (name, array) in result {
        dict.set_item(name, array.into_pyarray(py))?;
    }
    Ok(Some(dict))
}
#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::array;
    #[test]
    fn structural_feature_contract_missing_and_latest_tie() {
        assert_eq!(names().len(), 62);
        let a = array![[1.], [2.], [2.], [f64::NAN], [2.]];
        let features = feature_core(a.view(), a.view(), a.view(), a.view(), &names(), true)
            .unwrap()
            .unwrap();
        let get = |key: &str| &features.iter().find(|(n, _)| n == key).unwrap().1;
        assert_eq!(get("RANK5")[(2, 0)], 0.75);
        assert!(get("RANK5")[(3, 0)].is_nan());
        assert_eq!(get("IMAX5")[(4, 0)], 0.);
        assert!(get("IMAX5")[(3, 0)].is_nan());
        assert_eq!(get("IMIN5")[(4, 0)], 0.8);
        assert!(get("ROC5")[(4, 0)].is_nan());
        assert_eq!(get("KMID")[(2, 0)], 0.);
    }
}

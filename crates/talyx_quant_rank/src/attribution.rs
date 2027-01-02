//! Native Brinson-Fachler three-term attribution and Cariño linking.
//! The original Quant wrapper supplies the authoritative aligned group returns,
//! contributions, benchmark net returns and portfolio fee series. No Market
//! source, optimizer, provider, account or execution state is owned here.
use super::sum;
use numpy::{
    ndarray::{Array1, Array2, ArrayView1, ArrayView2},
    IntoPyArray, PyArray1, PyArray2, PyReadonlyArray1, PyReadonlyArray2,
};
use pyo3::{exceptions::PyValueError, prelude::*};

struct Linked {
    allocation: Array1<f64>,
    selection: Array1<f64>,
    interaction: Array1<f64>,
    borrow_drag: f64,
    margin_drag: f64,
    cost_drag: f64,
    net_total: f64,
    benchmark_total: f64,
}

fn reasonable(v: f64) -> bool {
    v.is_finite() && v.abs() <= 1e100
}
fn carino(rp: f64, rb: f64) -> Option<f64> {
    // Keep the original logarithmic limit for equality. Near-cancellation of
    // log1p in different system NumPy/libm formulations can amplify last-bit
    // differences close to the original branch threshold: use the precise
    // pre-existing Python path there, and near total capital exhaustion.
    if !reasonable(rp) || !reasonable(rb) || rp <= -1. + 1e-8 || rb <= -1. + 1e-8 {
        return None;
    }
    let d = rp - rb;
    if d.abs() > 1e-12 && d.abs() < 1e-8 {
        return None;
    }
    let k = if d.abs() > 1e-12 {
        (rp.ln_1p() - rb.ln_1p()) / d
    } else {
        1. / (1. + rp)
    };
    Some(if k.is_finite() { k } else { 1. })
}
fn compound(xs: ArrayView1<'_, f64>) -> f64 {
    xs.iter().fold(1., |prev, &x| prev * (1. + x)) - 1.
}

#[allow(clippy::too_many_arguments)]
fn link_core(
    wp: ArrayView2<'_, f64>,
    wb: ArrayView2<'_, f64>,
    pc: ArrayView2<'_, f64>,
    bc: ArrayView2<'_, f64>,
    pg: ArrayView2<'_, f64>,
    bg: ArrayView2<'_, f64>,
    rp: ArrayView1<'_, f64>,
    rb: ArrayView1<'_, f64>,
    bench_fee: ArrayView1<'_, f64>,
    ceff: ArrayView1<'_, f64>,
    borrow: ArrayView1<'_, f64>,
    margin: ArrayView1<'_, f64>,
) -> Option<Linked> {
    macro_rules! any_invalid_view {
        ($($a:ident),*) => { false $(|| $a.iter().copied().any(|v| !reasonable(v)))* };
    }
    if any_invalid_view!(wp, wb, pc, bc, pg, bg, rp, rb, bench_fee, ceff, borrow, margin) {
        return None;
    }
    let (days, groups) = wp.dim();
    let net_total = compound(rp);
    let benchmark_total = compound(rb);
    let k_total = carino(net_total, benchmark_total)?;
    let mut alpha = Vec::with_capacity(days);
    for t in 0..days {
        let a = if k_total.abs() <= 1e-15 {
            1.
        } else {
            carino(rp[t], rb[t])? / k_total
        };
        alpha.push(if a.is_finite() { a } else { 1. });
    }
    let mut allocation = Array1::zeros(groups);
    let mut selection = Array1::zeros(groups);
    let mut interaction = Array1::zeros(groups);
    // The original matrices are C-order and reduced down the non-contiguous
    // day axis; preserve its separate, non-fused rowwise accumulation.
    for t in 0..days {
        for g in 0..groups {
            let p = wp[(t, g)];
            let b = wb[(t, g)];
            let p_r = pg[(t, g)];
            let b_r = bg[(t, g)];
            let p_contrib = pc[(t, g)];
            let b_contrib = bc[(t, g)];
            let has_p = p.abs() > 1e-12;
            let has_b = b.abs() > 1e-12;
            let alloc = (p - b) * (b_r - rb[t]) - if has_b { 0. } else { b_contrib - b * b_r };
            let residual = p_contrib - p * b_r;
            let select = if has_p {
                b * (p_r - b_r)
            } else if has_b {
                residual
            } else {
                0.
            };
            let inter = if has_p {
                (p - b) * (p_r - b_r)
            } else if has_b {
                0.
            } else {
                residual
            };
            allocation[g] += alpha[t] * alloc;
            selection[g] += alpha[t] * select;
            interaction[g] += alpha[t] * inter;
        }
    }
    let costs: Vec<_> = (0..days)
        .map(|t| alpha[t] * (((bench_fee[t] - ceff[t]) - borrow[t]) - margin[t]))
        .collect();
    let bdrag: Vec<_> = (0..days).map(|t| alpha[t] * (-borrow[t])).collect();
    let mdrag: Vec<_> = (0..days).map(|t| alpha[t] * (-margin[t])).collect();
    let cost_drag = sum(&costs);
    let borrow_drag = sum(&bdrag);
    let margin_drag = sum(&mdrag);
    if allocation
        .iter()
        .chain(selection.iter())
        .chain(interaction.iter())
        .copied()
        .any(|v| !reasonable(v))
        || [
            cost_drag,
            borrow_drag,
            margin_drag,
            net_total,
            benchmark_total,
        ]
        .into_iter()
        .any(|v| !reasonable(v))
    {
        return None;
    }
    Some(Linked {
        allocation,
        selection,
        interaction,
        borrow_drag,
        margin_drag,
        cost_drag,
        net_total,
        benchmark_total,
    })
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[pyfunction]
pub fn link_attribution<'py>(
    py: Python<'py>,
    portfolio_weights: PyReadonlyArray2<'_, f64>,
    benchmark_weights: PyReadonlyArray2<'_, f64>,
    portfolio_contributions: PyReadonlyArray2<'_, f64>,
    benchmark_contributions: PyReadonlyArray2<'_, f64>,
    portfolio_group_returns: PyReadonlyArray2<'_, f64>,
    benchmark_group_returns: PyReadonlyArray2<'_, f64>,
    portfolio_net: PyReadonlyArray1<'_, f64>,
    benchmark_net: PyReadonlyArray1<'_, f64>,
    benchmark_fee: PyReadonlyArray1<'_, f64>,
    portfolio_fee: PyReadonlyArray1<'_, f64>,
    borrow: PyReadonlyArray1<'_, f64>,
    margin: PyReadonlyArray1<'_, f64>,
) -> PyResult<
    Option<(
        Bound<'py, PyArray1<f64>>,
        Bound<'py, PyArray1<f64>>,
        Bound<'py, PyArray1<f64>>,
        f64,
        f64,
        f64,
        f64,
        f64,
    )>,
> {
    let wp = portfolio_weights.as_array();
    let wb = benchmark_weights.as_array();
    let pc = portfolio_contributions.as_array();
    let bc = benchmark_contributions.as_array();
    let pg = portfolio_group_returns.as_array();
    let bg = benchmark_group_returns.as_array();
    let rp = portfolio_net.as_array();
    let rb = benchmark_net.as_array();
    let bf = benchmark_fee.as_array();
    let pf = portfolio_fee.as_array();
    let b = borrow.as_array();
    let m = margin.as_array();
    let shape = wp.dim();
    if [wb.dim(), pc.dim(), bc.dim(), pg.dim(), bg.dim()]
        .into_iter()
        .any(|a| a != shape)
        || [rp.len(), rb.len(), bf.len(), pf.len(), b.len(), m.len()]
            .into_iter()
            .any(|n| n != shape.0)
    {
        return Err(PyValueError::new_err(
            "Attribution inputs must have the original aligned group and daily shapes",
        ));
    }
    Ok(
        link_core(wp, wb, pc, bc, pg, bg, rp, rb, bf, pf, b, m).map(|out| {
            (
                out.allocation.into_pyarray(py),
                out.selection.into_pyarray(py),
                out.interaction.into_pyarray(py),
                out.borrow_drag,
                out.margin_drag,
                out.cost_drag,
                out.net_total,
                out.benchmark_total,
            )
        }),
    )
}

/// Group identities, calendar alignment and authoritative cash totals are
/// supplied by the existing Python wrapper. Signed asset contributions must
/// not disappear when a group's net holding is zero.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn group_core(
    wa: ArrayView2<'_, f64>,
    ba: ArrayView2<'_, f64>,
    returns: ArrayView2<'_, f64>,
    ids: ArrayView1<'_, i64>,
    n_groups: usize,
    has_cash: bool,
    p_cash: ArrayView1<'_, f64>,
    b_cash: ArrayView1<'_, f64>,
    p_idle: ArrayView1<'_, f64>,
    b_idle: ArrayView1<'_, f64>,
    cash_rate: ArrayView1<'_, f64>,
) -> Option<(
    Array2<f64>,
    Array2<f64>,
    Array2<f64>,
    Array2<f64>,
    Array2<f64>,
    Array2<f64>,
)> {
    macro_rules! any_bad{($($a:ident),*)=>{false $(|| $a.iter().copied().any(|v| !reasonable(v)))*}}
    if any_bad!(wa, ba, returns, p_cash, b_cash, p_idle, b_idle, cash_rate) {
        return None;
    }
    let (days, assets) = wa.dim();
    let total = n_groups.checked_add(usize::from(has_cash))?;
    let mut counts = vec![0usize; n_groups];
    for &id in ids.iter() {
        counts[id as usize] += 1;
    }
    let mut wp = Array2::<f64>::zeros((days, total));
    let mut wb = wp.clone();
    let mut pc = wp.clone();
    let mut bc = wp.clone();
    let mut pg = wp.clone();
    let mut bg = wp.clone();
    let mut equal = vec![0.; n_groups];
    // Use original asset order. The source group matrices from pandas are
    // normally Fortran-strided and sum each row separately. Avoid fusing
    // multiplication/accumulation.
    let ambiguous_threshold = |w: f64| w.abs() > 5e-13 && w.abs() < 2e-12;
    for t in 0..days {
        equal.fill(0.);
        for j in 0..assets {
            let g = ids[j] as usize;
            let p = wa[(t, j)];
            let b = ba[(t, j)];
            let r = returns[(t, j)];
            wp[(t, g)] += p;
            wb[(t, g)] += b;
            pc[(t, g)] += p * r;
            bc[(t, g)] += b * r;
            equal[g] += r;
        }
        for g in 0..n_groups {
            let p = wp[(t, g)];
            let b = wb[(t, g)];
            if ambiguous_threshold(p) || ambiguous_threshold(b) {
                return None;
            }
            let ew = if counts[g] == 0 {
                0.
            } else {
                equal[g] / counts[g] as f64
            };
            bg[(t, g)] = if b.abs() > 1e-12 { bc[(t, g)] / b } else { ew };
            pg[(t, g)] = if p.abs() > 1e-12 {
                pc[(t, g)] / p
            } else {
                bg[(t, g)]
            };
        }
        if has_cash {
            let g = n_groups;
            let p = p_cash[t];
            let b = b_cash[t];
            let rf = cash_rate[t];
            wp[(t, g)] = p;
            wb[(t, g)] = b;
            pc[(t, g)] = p_idle[t] * rf;
            bc[(t, g)] = b_idle[t] * rf;
            bg[(t, g)] = if b.abs() > 1e-12 { bc[(t, g)] / b } else { rf };
            pg[(t, g)] = if p.abs() > 1e-12 {
                pc[(t, g)] / p
            } else {
                bg[(t, g)]
            };
        }
    }
    if any_bad!(wp, wb, pc, bc, pg, bg) {
        return None;
    }
    Some((wp, wb, pc, bc, pg, bg))
}
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
#[pyfunction]
pub fn group_attribution_inputs<'py>(
    py: Python<'py>,
    portfolio: PyReadonlyArray2<'_, f64>,
    benchmark: PyReadonlyArray2<'_, f64>,
    returns: PyReadonlyArray2<'_, f64>,
    group_ids: PyReadonlyArray1<'_, i64>,
    n_groups: usize,
    has_cash: bool,
    portfolio_cash: PyReadonlyArray1<'_, f64>,
    benchmark_cash: PyReadonlyArray1<'_, f64>,
    portfolio_idle: PyReadonlyArray1<'_, f64>,
    benchmark_idle: PyReadonlyArray1<'_, f64>,
    cash_rate: PyReadonlyArray1<'_, f64>,
) -> PyResult<
    Option<(
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray2<f64>>,
        Bound<'py, PyArray2<f64>>,
    )>,
> {
    let wa = portfolio.as_array();
    let ba = benchmark.as_array();
    let r = returns.as_array();
    let ids = group_ids.as_array();
    let p = portfolio_cash.as_array();
    let b = benchmark_cash.as_array();
    let pi = portfolio_idle.as_array();
    let bi = benchmark_idle.as_array();
    let rf = cash_rate.as_array();
    let shape = wa.dim();
    if ba.dim() != shape
        || r.dim() != shape
        || ids.len() != shape.1
        || n_groups > shape.1
        || ids.iter().any(|&g| g < 0 || g as usize >= n_groups)
        || [p.len(), b.len(), pi.len(), bi.len(), rf.len()]
            .into_iter()
            .any(|n| n != shape.0)
    {
        return Err(PyValueError::new_err(
            "Attribution source matrices, original group IDs and cash arrays must align",
        ));
    }
    Ok(
        group_core(wa, ba, r, ids, n_groups, has_cash, p, b, pi, bi, rf).map(
            |(wp, wb, pc, bc, pg, bg)| {
                (
                    wp.into_pyarray(py),
                    wb.into_pyarray(py),
                    pc.into_pyarray(py),
                    bc.into_pyarray(py),
                    pg.into_pyarray(py),
                    bg.into_pyarray(py),
                )
            },
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use numpy::ndarray::array;
    #[test]
    fn equality_and_signed_term_closure() {
        assert_eq!(carino(0.02, 0.02), Some(1. / 1.02));
        assert!(carino(-1., 0.).is_none());
        let wp = array![[0., 0.], [0.7, 0.3]];
        let wb = array![[0., 0.], [0.5, 0.5]];
        let pg = array![[0., 0.], [0.03, -0.02]];
        let bg = pg.clone();
        let pc = &wp * &pg;
        let bc = &wb * &bg;
        let p = array![-0.001, 0.015];
        let b = array![0., 0.005];
        let fee = array![0.001, 0.];
        let zero = array![0., 0.];
        let out = link_core(
            wp.view(),
            wb.view(),
            pc.view(),
            bc.view(),
            pg.view(),
            bg.view(),
            p.view(),
            b.view(),
            zero.view(),
            fee.view(),
            zero.view(),
            zero.view(),
        )
        .unwrap();
        assert!(
            (out.allocation.sum() + out.selection.sum() + out.interaction.sum() + out.cost_drag
                - (out.net_total - out.benchmark_total))
                .abs()
                < 1e-14
        );
    }
}

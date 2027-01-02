//! Quant-owned PIT schedules, not a data provider or an exchange calendar.
//! Python retains date/currency normalization and cadence using original records.
use pyo3::prelude::*;
use std::collections::BTreeSet;

type Stamp = i128;
type Fact = (Stamp, Stamp, i128, f64);
type FactSchedule = (Vec<Stamp>, Vec<f64>, Vec<Stamp>);
type Share = (Stamp, i64, Stamp, i64, f64, Option<Stamp>);
type Split = (Stamp, i64, f64);
type Dividend = (Stamp, Stamp, i64, f64);
type ValueSchedule = (Vec<Stamp>, Vec<f64>);
type DividendSchedule = (Vec<Stamp>, Vec<f64>, Vec<bool>);

fn fact_core(rows: &[Fact], known_lim: Stamp, period_lim: Stamp) -> FactSchedule {
    let (mut starts, mut vals, mut stales) = (Vec::new(), Vec::new(), Vec::new());
    let mut best: Option<(Stamp, Stamp, i128, f64)> = None;
    let mut idx = 0;
    while idx < rows.len() {
        let cur_k = rows[idx].0;
        let mut changed = false;
        while idx < rows.len() && rows[idx].0 == cur_k {
            let (known, period, revision, val) = rows[idx];
            if best.is_none_or(|(p, k, r, _)| (period, known, revision) > (p, k, r)) {
                best = Some((period, known, revision, val));
                changed = true;
            }
            idx += 1;
        }
        if changed {
            let (period, known, _, val) = best.unwrap();
            starts.push(cur_k);
            if val.is_finite() {
                vals.push(val);
                stales.push((known + known_lim).min(period + period_lim));
            } else {
                vals.push(f64::NAN);
                stales.push(-1);
            }
        }
    }
    (starts, vals, stales)
}

#[pyfunction]
pub fn pit_fact_schedule(
    rows: Vec<Fact>,
    known_lim: Stamp,
    period_lim: Stamp,
) -> PyResult<FactSchedule> {
    // Python integers can exceed i128. Refuse unsafe sums, preserving the original
    // caller's exact arithmetic through its explicit overflow fallback.
    if rows.iter().any(|&(k, p, _, _)| {
        k.checked_add(known_lim).is_none() || p.checked_add(period_lim).is_none()
    }) {
        return Err(pyo3::exceptions::PyOverflowError::new_err(
            "PIT timestamp exceeds native range",
        ));
    }
    Ok(fact_core(&rows, known_lim, period_lim))
}

fn same(a: f64, b: f64) -> bool {
    a == b || (a.is_nan() && b.is_nan())
}

fn shares_core(mut shares: Vec<Share>, mut splits: Vec<Split>) -> ValueSchedule {
    let (mut starts, mut values) = (Vec::new(), Vec::new());
    if shares.is_empty() {
        return (starts, values);
    }
    // Stable Python ordering, including duplicate equal effective timestamps.
    shares.sort_by_key(|x| x.0);
    splits.sort_by_key(|x| x.0);
    let (mut sh, mut sp) = (0, 0);
    let mut best: Option<Share> = None;
    let mut expire: Option<Stamp> = None;
    let mut active_splits: Vec<(i64, f64)> = Vec::new();
    while sh < shares.len() || sp < splits.len() || expire.is_some() {
        let ts = [
            shares.get(sh).map(|x| x.0),
            splits.get(sp).map(|x| x.0),
            expire,
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap();
        while sh < shares.len() && shares[sh].0 <= ts {
            let item = shares[sh];
            if best.is_none_or(|b| (item.1, item.2, item.3) > (b.1, b.2, b.3)) {
                best = Some(item);
            }
            sh += 1;
        }
        while sp < splits.len() && splits[sp].0 <= ts {
            active_splits.push((splits[sp].1, splits[sp].2));
            sp += 1;
        }
        let val = match best {
            None => {
                expire = None;
                f64::NAN
            }
            Some((_, _, _, _, _, expiry)) if expiry.is_some_and(|e| ts >= e) => {
                expire = None;
                f64::NAN
            }
            Some((_, day, _, _, amount, expiry)) => {
                expire = expiry;
                let mut factor = 1.0;
                for &(ex_day, ratio) in &active_splits {
                    if ex_day > day {
                        factor *= ratio;
                    }
                }
                amount * factor
            }
        };
        if values.last().is_some_and(|&last| same(val, last)) {
            continue;
        }
        starts.push(ts);
        values.push(val);
    }
    (starts, values)
}

#[pyfunction]
pub fn pit_effective_shares_schedule(shares: Vec<Share>, splits: Vec<Split>) -> ValueSchedule {
    shares_core(shares, splits)
}

fn dividend_core(
    first_known: Stamp,
    mut windows: Vec<Dividend>,
    mut splits: Vec<Split>,
) -> DividendSchedule {
    let (mut starts, mut sums, mut flags) = (Vec::new(), Vec::new(), Vec::new());
    windows.sort_by_key(|x| x.0);
    splits.sort_by_key(|x| x.0);
    let mut changes = BTreeSet::from([first_known]);
    for &(enter, exit, _, _) in &windows {
        changes.insert(enter);
        changes.insert(exit);
    }
    for &(ts, _, _) in &splits {
        changes.insert(ts);
    }
    let (mut div, mut sp) = (0, 0);
    let mut active_divs: Vec<(Stamp, i64, f64)> = Vec::new();
    let mut active_splits: Vec<(i64, f64)> = Vec::new();
    for ts in changes {
        // Python branches differ in whether expired rows are removed before or
        // after new rows, but survivor order is identical.
        while div < windows.len() && windows[div].0 <= ts {
            let (_, exit, day, amt) = windows[div];
            if exit > ts {
                active_divs.push((exit, day, amt));
            }
            div += 1;
        }
        active_divs.retain(|x| x.0 > ts);
        while sp < splits.len() && splits[sp].0 <= ts {
            active_splits.push((splits[sp].1, splits[sp].2));
            sp += 1;
        }
        let has_act = ts >= first_known;
        let dsum = if !has_act {
            f64::NAN
        } else {
            let mut total = 0.0;
            for &(_, day, amt) in &active_divs {
                let mut factor = 1.0;
                for &(ex_day, ratio) in &active_splits {
                    if ex_day > day {
                        factor *= ratio;
                    }
                }
                if factor > 0.0 {
                    total += amt / factor;
                }
            }
            total
        };
        if flags.last().is_some_and(|&last| last == has_act)
            && sums.last().is_some_and(|&last| same(dsum, last))
        {
            continue;
        }
        starts.push(ts);
        sums.push(dsum);
        flags.push(has_act);
    }
    (starts, sums, flags)
}

#[pyfunction]
pub fn pit_trailing_div_schedule(
    first_known: Stamp,
    windows: Vec<Dividend>,
    splits: Vec<Split>,
) -> DividendSchedule {
    dividend_core(first_known, windows, splits)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fact_restatement_stale_invalid_and_ties() {
        let (t, v, s) = fact_core(
            &[
                (10, 1, 0, 2.),
                (10, 1, 0, 55.),
                (11, 0, 9, 99.),
                (12, 1, 1, 3.),
                (13, 2, 0, f64::INFINITY),
                (14, 2, 0, 4.),
            ],
            100,
            20,
        );
        assert_eq!(t, [10, 12, 13, 14]);
        assert_eq!(v[0..2], [2., 3.]);
        assert!(v[2].is_nan());
        assert_eq!(v[3], 4.);
        assert_eq!(s, [21, 21, -1, 22]);
    }
    #[test]
    fn shares_same_day_and_expiry() {
        let (t, v) = shares_core(
            vec![
                (10, 1, 8, 1, 2., Some(30)),
                (12, 1, 8, 2, 3., Some(30)),
                (40, 3, 40, 1, 7., Some(35)),
            ],
            vec![(10, 1, 10.), (20, 2, 2.)],
        );
        assert_eq!(t, [10, 12, 20, 30]);
        assert_eq!(&v[..3], &[2., 3., 6.]);
        assert!(v[3].is_nan());
    }
    #[test]
    fn dividend_window_and_future_known_split() {
        let (t, v, flags) = dividend_core(
            3,
            vec![(3, 20, 1, 8.), (4, 30, 2, 4.)],
            vec![(2, 0, 5.), (5, 2, 2.), (8, 3, 2.)],
        );
        assert_eq!(t, [2, 3, 4, 5, 8, 20, 30]);
        assert!(!flags[0]);
        assert!(v[0].is_nan());
        assert_eq!(&v[1..], &[8., 12., 8., 4., 2., 0.]);
    }
}

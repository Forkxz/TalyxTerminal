"""PIT schedule compiler equivalence on deterministic original normalized records."""
from datetime import date, timedelta

import numpy as np
import pytest

from modules.quant.native.fundamentals import math as M

pytestmark = pytest.mark.skipif(M._pit_core is None, reason="build native PIT module")


def _assert_equal(actual, expected):
    assert type(actual) is type(expected)
    if actual is None:
        return
    for key in actual.__dataclass_fields__:
        np.testing.assert_array_equal(getattr(actual, key), getattr(expected, key))


def _compare(monkeypatch, fn, *args, **kwargs):
    native = M._pit_core
    with monkeypatch.context() as patch:
        patch.setattr(M, "_pit_core", None)
        expect = fn(*args, **kwargs)
    assert M._pit_core is native
    result = fn(*args, **kwargs)
    _assert_equal(result, expect)
    return result


@pytest.mark.parametrize("cadence", ["annual", "quarterly"])
@pytest.mark.parametrize("presorted", [True, False])
def test_fact_restatement_ties_expiry_nonfinite(monkeypatch, cadence, presorted):
    rng = np.random.default_rng(42)
    origin = M.day_start_ns(date(2020, 1, 1))
    rows = []
    for i in range(100):
        period = origin + int(rng.integers(0, 1100)) * M.DAY_NS
        known = period + int(rng.integers(0, 500)) * M.DAY_NS
        revision = int(rng.integers(0, 3))
        val = float(rng.choice([0., 1., -5., np.nan, np.inf, -np.inf, -0.]))
        rows.append((known, period, revision, val, "FY" if i % 2 else "FQ"))
        if i % 5 == 0:
            rows.append((known, period, revision, 500., "FY"))
    if presorted: rows.sort(key=lambda r: r[0])
    actual = _compare(monkeypatch, M.compile_pit_fact_schedule, tuple(rows), cadence, presorted=presorted)
    for start, expire in zip(actual.starts_ns, actual.stale_ns):
        for cutoff in (start-1, start, start+1, expire-1, expire, expire+1):
            val, stale = M.lookup_pit_fact(actual, cutoff)
            with monkeypatch.context() as patch:
                patch.setattr(M, "_pit_core", None)
                expected = M.compile_pit_fact_schedule(tuple(rows), cadence, presorted=presorted)
            expected_val, expected_stale = M.lookup_pit_fact(expected, cutoff)
            np.testing.assert_array_equal(val, expected_val)
            assert stale == expected_stale
    _compare(monkeypatch, M.compile_pit_fact_schedule, M.AnnualMetricRows(rows), "quarterly")


@pytest.mark.parametrize("tz", ["UTC", "America/New_York", "Asia/Hong_Kong"])
@pytest.mark.parametrize("cadence", ["quarterly", "annual", None])
def test_share_events_ties_splits_staleness(monkeypatch, tz, cadence):
    rng = np.random.default_rng(18)
    origin = date(2021, 1, 1)
    shares = []
    for i in range(60):
        day = origin + timedelta(days=int(rng.integers(0, 900)))
        observed = M.day_start_ns(day, "UTC" if i % 2 else tz)
        known = observed + int(rng.integers(0, 500)) * M.DAY_NS
        kind = str(rng.choice(["outstanding","total","float","weighted_average","unknown"]))
        value = float(rng.choice([1.,2.,5e6,1e-300,0.,np.nan,np.inf]))
        shares.append(M.ShareObservation(observed,value,kind,known))
        if i % 7 == 0: shares.append(M.ShareObservation(observed,99.,kind,known))
    splits = [
        M.SplitEvent(M.day_start_ns(origin + timedelta(days=i), tz),
                     float(rng.choice([0.,.5,2.,np.nan,1.25])), M.day_start_ns(origin + timedelta(days=i+30),tz))
        for i in range(0, 1000, 19)
    ]
    _compare(monkeypatch,M.compile_effective_shares_schedule,tuple(shares),tuple(splits),tz_name=tz,reporting_cadence=cadence)
    _compare(monkeypatch,M.compile_effective_shares_schedule,(),tuple(splits),tz_name=tz,reporting_cadence=cadence)


@pytest.mark.parametrize("tz", ["UTC", "America/New_York", "Asia/Hong_Kong"])
@pytest.mark.parametrize("with_splits", [False, True])
def test_trailing_dividends_known_windows_different_currencies(monkeypatch, tz, with_splits):
    rng = np.random.default_rng(25)
    origin = date(2020, 2, 29)
    dividends = []
    for i in range(70):
        observed = M.day_start_ns(origin+timedelta(days=int(rng.integers(0, 900))), "UTC" if i % 2 else tz)
        known = observed + int(rng.integers(-30,500))*M.DAY_NS
        dividends.append(M.CashDividendEvent(observed,float(rng.choice([1.,.25,2.,0.,np.nan,np.inf])),"USD",known))
    splits = [
        M.SplitEvent(M.day_start_ns(origin+timedelta(days=i),tz),float(rng.choice([.5,2.,0.,np.inf,1.25])),
                     M.day_start_ns(origin+timedelta(days=i+31),tz))
        for i in range(0,1000,23)
    ] if with_splits else []
    _compare(monkeypatch,M.compile_trailing_div_schedule,tuple(dividends),tuple(splits),tz_name=tz,trade_currency="USD")
    _compare(monkeypatch,M.compile_trailing_div_schedule,(),tuple(splits),tz_name=tz,trade_currency="USD")
    assert M.compile_trailing_div_schedule(tuple(dividends),splits,tz_name=tz,trade_currency="HKD") is None


def test_native_path_exact_fallback_range(monkeypatch):
    core = M._pit_core
    class Tracking:
        def __init__(self): self.calls=[]
        def __getattr__(self,name):
            def wrap(*args,**kwargs):
                self.calls.append(name)
                return getattr(core,name)(*args,**kwargs)
            return wrap
    tracker=Tracking()
    monkeypatch.setattr(M,"_pit_core",tracker)
    p=M.day_start_ns(date(2024,1,1))
    assert M.compile_pit_fact_schedule(((p,p,0,2.),)).vals==(2.,)
    assert M.compile_effective_shares_schedule((M.ShareObservation(p,2.,"total",p),),(),reporting_cadence=None).eff_shares==(2.,)
    assert M.compile_trailing_div_schedule((M.CashDividendEvent(p,2.,"USD",p),),(),trade_currency="USD").div_sums==(2.,0.)
    assert tracker.calls==["pit_fact_schedule","pit_effective_shares_schedule","pit_trailing_div_schedule"]
    # Valid Python integer past native extraction range: fallback unchanged.
    huge=1<<135
    assert M.compile_pit_fact_schedule(((huge,huge,0,1.),)).starts_ns==(huge,)

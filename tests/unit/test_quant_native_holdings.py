"""Differential gate for native signed portfolio accounting (no provider or trades)."""
import numpy as np
import pandas as pd
import pytest

from modules.quant.native import allocation_holdings as H

pytestmark = pytest.mark.skipif(H._hold_rows_core is None, reason="build Quant native extension first")


@pytest.mark.parametrize("shape", [(0,0),(0,3),(1,1),(25,2),(40,3),(75,8),(75,17),(100,130)])
@pytest.mark.parametrize("order", ["C","F"])
def test_signed_holding_matches_original(shape, order, monkeypatch):
    n,m=shape
    rng=np.random.default_rng(2027+n+m)
    w=rng.normal(0.0,0.25,size=m)
    if m:
        w=w/(max(np.abs(w).sum(),1e-8))*1.6
    rows=np.array(rng.normal(0.0003,0.009,size=shape),order=order)
    if n>=3 and m:
        rows[0,0]=np.nan
        rows[2,-1]=np.nan
    eligible=(rng.random(m)>0.3).astype(float)
    cash=rng.uniform(-0.0001,0.0002,size=n)
    years=rng.uniform(0.0,4/365,size=n)
    kwargs=dict(cash_rate=cash,borrow_pct=4.5,margin_interest_pct=5.2,borrow_eligible=eligible,year_frac=years,return_borrow=True,return_margin=True)
    core=H._hold_rows_core
    with monkeypatch.context() as patch:
        patch.setattr(H,"_hold_rows_core",None)
        expected=H.hold_period(w,rows,**kwargs)
    # Prove native ordinary holdings do not silently call NumPy recurrence.
    def fail(*args,**kwargs):
        raise AssertionError("Unexpected Python holding fallback")
    monkeypatch.setattr(H,"_python_hold_rows",fail)
    assert H._hold_rows_core is core
    actual=H.hold_period(w,rows,**kwargs)
    for old,new in zip(expected,actual,strict=True):
        np.testing.assert_allclose(new,old,rtol=2e-12,atol=2e-14)
        assert new.shape==old.shape and new.dtype==old.dtype
    assert actual[0].flags.f_contiguous==expected[0].flags.f_contiguous


@pytest.mark.parametrize("return_borrow,return_margin",[(False,False),(True,False),(False,True),(True,True)])
def test_original_calendar_cash_and_return_flags(return_borrow,return_margin,monkeypatch):
    dates=pd.DatetimeIndex(["2025-01-03","2025-01-06","2025-01-07","2025-01-09"],tz="UTC")
    returns=pd.DataFrame([[.01,-.03],[np.nan,.02],[.04,-.01],[-.015,.0]],index=dates,columns=["A","B"])
    cash=pd.Series([0.002,np.nan,-.0001],index=dates[[0,1,3]])
    args=dict(cash_rate=cash,borrow_pct=5.0,margin_interest_pct=8.0,return_borrow=return_borrow,return_margin=return_margin)
    with monkeypatch.context() as patch:
        patch.setattr(H,"_hold_rows_core",None)
        expected=H.hold_period([1.1,-.35],returns,**args)
    actual=H.hold_period([1.1,-.35],returns,**args)
    assert len(actual)==3+return_borrow+return_margin
    for old,new in zip(expected,actual,strict=True):
        np.testing.assert_allclose(new,old,rtol=2e-12,atol=2e-14)


@pytest.mark.parametrize("w,rows", [([1.0],[[-1.0],[0.03]]),([1.0],[[-1.0+1e-10],[0.03]]),([1.0],[[np.inf],[0.03]]),([1.0],[[1e110],[0.03]]),([np.nan],[[0.03]])])
def test_exhaustion_and_extreme_keep_original_numpy(w,rows,monkeypatch):
    with np.errstate(all="ignore"):
        with monkeypatch.context() as patch:
            patch.setattr(H,"_hold_rows_core",None)
            expected=H.hold_period(w,rows,return_borrow=True,return_margin=True)
        old=H._python_hold_rows
        calls=[]
        def retain(*args):
            calls.append(1)
            return old(*args)
        monkeypatch.setattr(H,"_python_hold_rows",retain)
        actual=H.hold_period(w,rows,return_borrow=True,return_margin=True)
        assert calls==[1]
        for a,b in zip(actual,expected,strict=True):
            np.testing.assert_array_equal(a,b)


def test_native_rejects_malformed_aligned_shapes():
    core=H._hold_rows_core
    with pytest.raises(ValueError,match="aligned shape"):
        core.hold_rows(np.array([1.,0.]),np.ones((4,3)),np.zeros(4),0.,0.,np.ones(2),np.zeros(4))

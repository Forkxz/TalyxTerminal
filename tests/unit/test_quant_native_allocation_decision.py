"""Exact native Allocation decision preparation against original Pandas planner."""
from __future__ import annotations
import numpy as np
import pandas as pd
import pytest

from modules.quant.native import allocation_calendar as C
from modules.quant.native import allocation_work as W

pytestmark=pytest.mark.skipif(C._decision_core is None,reason="build native backend")

@pytest.mark.parametrize("size",[0,1,12,65,180])
@pytest.mark.parametrize("assets",[0,1,4])
@pytest.mark.parametrize("frequency",["daily","weekly","monthly"])
def test_calendar_schedule_exact(size,assets,frequency,monkeypatch):
    rng=np.random.default_rng(531)
    index=pd.bdate_range("2025-01-01",periods=size)
    cols=[f"A{i}" for i in range(assets)]
    traded=pd.DataFrame(rng.random((size,assets))>.3,index=index,columns=cols)
    own={name:rng.random(size)>.25 for name in cols}
    member=pd.DataFrame(rng.random((size,assets))>.1,index=index,columns=cols)
    monkeypatch.setattr(C,"calendar_masks",lambda *a,**kw:own)
    first=7
    got=C.select_rebalance_schedule(index,traded,frequency,first,member=member)
    if size<2:
        assert not got;return
    periods=index.to_period(C.PERIOD_CODE[frequency])
    removed=[~member[a].to_numpy() for a in cols]
    expected=C._python_schedule_positions(periods,size,cols,own,removed,first)
    direct=C._decision_core.allocation_calendar_schedule(pd.factorize(periods,sort=False)[0].astype(np.int64),
        np.column_stack([own[a] for a in cols]) if cols else np.empty((size,0),bool),
        np.column_stack(removed) if cols else np.empty((size,0),bool),first)
    assert direct==expected
    assert [(r["decisionPos"],r["effectivePos"],bool(r["deferralNotice"])) for r in got]==expected

@pytest.mark.parametrize("size",[2,24,80])
@pytest.mark.parametrize("assets",[1,4])
def test_stale_and_execution_flags_exact(size,assets,monkeypatch):
    rng=np.random.default_rng(51)
    cols=[f"A{i}" for i in range(assets)]
    traded=pd.DataFrame(rng.random((size,assets))>.4,columns=cols)
    own={name:rng.random(size)>.1 for name in cols}
    if size>20:
        traded.iloc[-20:,0]=False;own[cols[0]][-20:]=True
    for pos in range(size):
        expected=C._python_stale_at(traded,pos,own)
        assert C._detect_stale_at(traded,pos,cal_active=own)==expected
    for first in (0,size//2,size-1):
        need=cols[:1];required=cols
        expected=W._python_execution_availability(traded,first,size-1,need,required)
        assert W._execution_availability(traded,first,size-1,need,required)==expected
    if size>20:
        assert cols[0] in C._detect_stale_at(traded,size-1,cal_active=own)
    # Actual ordinary public wrappers must not invoke original fallback.
    monkeypatch.setattr(C,"_python_stale_at",lambda *a:pytest.fail("unexpected stale fallback"))
    monkeypatch.setattr(W,"_python_execution_availability",lambda *a:pytest.fail("unexpected execution fallback"))
    C._detect_stale_at(traded,size-1,cal_active=own)
    W._execution_availability(traded,0,size-1,cols[:1],cols)

@pytest.mark.parametrize("shape",[(0,4),(4,0),(1,1),(30,4),(100,7)])
@pytest.mark.parametrize("layout",["C","F"])
def test_publication_and_cumulative_pending_exact(shape,layout):
    rng=np.random.default_rng(828)
    n,m=shape
    index=pd.date_range("2025-01-01",periods=n)
    col=list(range(m))
    values=np.array(rng.normal(0.,.02,size=shape),order=layout)
    stamps=np.array(rng.integers(0,50,size=shape),dtype=float,order=layout)
    if values.size:
        values.flat[::11]=np.nan
        stamps.flat[::7]=np.nan
    returns=pd.DataFrame(values,index=index,columns=col,copy=False)
    known=pd.DataFrame(stamps,index=index,columns=col,copy=False)
    late,pending=W._python_publication_pending(returns,known,25.)
    actual_late,actual_pending=W._publication_pending(returns,known,25.)
    pd.testing.assert_frame_equal(late,actual_late,check_exact=True)
    if pending is None:assert actual_pending is None
    else:pd.testing.assert_frame_equal(pending,actual_pending,check_exact=True)
    direct=W._decision_core.allocation_publication_pending(values,stamps,25.)
    assert direct is not None
    np.testing.assert_array_equal(direct[0],late.to_numpy())
    if pending is not None:np.testing.assert_array_equal(direct[1],pending.to_numpy())

def test_causal_view_native_ordinary_and_boundary_fallback(monkeypatch):
    idx=pd.date_range("2025-01-01",periods=5)
    r=pd.DataFrame({"A":[.1,.2,np.nan,-.1,.2],"B":[.2,.1,.1,.1,-.1]},index=idx)
    known=pd.DataFrame({"A":[0,3,3,0,0],"B":[0,0,0,0,0]},index=idx)
    prices=(1+r).cumprod()
    late,pending=W._python_publication_pending(r,known,2.)
    wanted=r.mask(late);wanted_prices=prices.div(pending)
    monkeypatch.setattr(W,"_python_publication_pending",lambda *a:pytest.fail("unexpected native publication fallback"))
    v,p=W._visible_state(r,prices,known,None,4,2.)
    pd.testing.assert_frame_equal(v,wanted,check_exact=True)
    pd.testing.assert_frame_equal(p,wanted_prices,check_exact=True)
    changed=r.copy();changed.loc[idx[1],"A"]=.9
    later,_=W._visible_state(changed,prices,known,None,4,2.)
    pd.testing.assert_frame_equal(later,wanted,check_exact=True)
    bad=r.copy();bad.loc[idx[1],"A"]=-1.
    assert W._decision_core.allocation_publication_pending(bad.to_numpy(),known.to_numpy(dtype=float),2.) is None
    assert W._decision_core.allocation_publication_pending(r.to_numpy(),known.to_numpy(dtype=float),float(2**53)) is None

def test_publication_alignment_fallback_original():
    r=pd.DataFrame({"A":[.1,.2],"B":[.3,.4]})
    # Deliberately differently ordered axes and original nonnumeric knownAt.
    known=pd.DataFrame({"B":[0,2],"A":[2,0]})
    old=W._python_publication_pending(r,known,1.)
    current=W._publication_pending(r,known,1.)
    for a,b in zip(old,current):pd.testing.assert_frame_equal(a,b,check_exact=True)

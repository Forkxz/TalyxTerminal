"""Actual Allocation numerical data-preparation differential gate."""
import numpy as np
import pandas as pd
import pytest

from modules.quant.native import allocation_prices as P
from modules.quant.native import allocation_results as R

pytestmark=pytest.mark.skipif(P._temporal_core is None,reason="build native Quant extension first")


@pytest.mark.parametrize("periods,rows,cols",[(1,5,1),(4,10,3),(8,40,6),(12,120,17)])
def test_period_last_nonmissing_and_denominator_exact(periods,rows,cols):
    rng=np.random.default_rng(rows+cols)
    codes=np.resize(np.arange(periods),rows).astype(np.int64)
    rng.shuffle(codes)
    closes=rng.uniform(10,20,(rows,cols))
    closes[rng.random(closes.shape)<.3]=np.nan
    closes[0,0]=0
    if cols>1:closes[codes==1,1]=np.nan
    completed=max(1,periods-1)
    grouped=pd.DataFrame(closes).groupby(codes).last().iloc[:completed]
    with np.errstate(all="ignore"):
        expected=(grouped/grouped.ffill().shift(1)-1.).iloc[1:].to_numpy()
        native=P._temporal_core.period_close_returns(closes,codes,completed)
    np.testing.assert_array_equal(native,expected)


@pytest.mark.parametrize("frequency",["weekly","monthly"])
@pytest.mark.parametrize("tz",[None,"UTC","America/New_York"])
def test_original_causal_complete_period_dataframe(frequency,tz,monkeypatch):
    date=pd.bdate_range("2025-01-01","2025-04-18",tz=tz,name="decision")
    rng=np.random.default_rng(531)
    closes=pd.DataFrame(rng.uniform(50.,100.,(len(date),4)),index=date,columns=list("ABCD"))
    closes.loc[date[2:11],"A"]=np.nan
    closes.loc[date[18:30],"B"]=np.nan
    closes.loc[date[50:],"C"]=np.nan
    # Truncate to Wednesday of partial week / month; preserve UTC-naive
    # published date labels, last non-missing close, and original columns.
    as_of=date[-8]
    run=P.complete_weekly_returns if frequency=="weekly" else P.complete_monthly_returns
    with monkeypatch.context() as patch:
        patch.setattr(P,"_temporal_core",None)
        expected=run(closes,as_of=as_of)
    def fail(*args,**kwargs):raise AssertionError("Unexpected pandas period fallback")
    monkeypatch.setattr(P,"_python_period_returns",fail)
    actual=run(closes,as_of=as_of)
    pd.testing.assert_frame_equal(actual,expected,check_exact=True)
    assert actual.to_numpy().flags.c_contiguous==expected.to_numpy().flags.c_contiguous
    assert actual.to_numpy().flags.f_contiguous==expected.to_numpy().flags.f_contiguous


def test_fragmented_dataframe_keeps_original_layout(monkeypatch):
    dates=pd.bdate_range("2025-01-01","2025-04-18")
    data=pd.concat([pd.Series(np.arange(len(dates),dtype=float)+i+10,index=dates,name=str(i)) for i in range(3)],axis=1)
    with monkeypatch.context() as patch:
        patch.setattr(P,"_temporal_core",None)
        expected=P.complete_weekly_returns(data)
    actual=P.complete_weekly_returns(data)
    pd.testing.assert_frame_equal(actual,expected,check_exact=True)
    assert actual.to_numpy().flags.c_contiguous==expected.to_numpy().flags.c_contiguous
    assert actual.to_numpy().flags.f_contiguous==expected.to_numpy().flags.f_contiguous


def test_original_funding_duplicate_boundaries_nonmonotonic_exact(monkeypatch):
    index=pd.date_range("2025-03-01",periods=5,tz="UTC")
    timing=pd.Series([10,20,18,30,40],index=index)
    events={"P":[{"time":20,"rate":.002},{"time":10,"rate":.9},{"time":12,"rate":-.001},
                 {"time":20,"rate":.003},{"time":21,"rate":.004},{"time":30,"rate":-.002},
                 {"time":31,"rate":.003},{"time":41,"rate":.5}]}
    kwargs=dict(perp_columns=["P","MISSING"],close_ms_by_col={"P":timing},fallback_close_ms=timing)
    with monkeypatch.context() as patch:
        patch.setattr(P,"_temporal_core",None)
        expected,missing=P.aggregate_daily_funding(index,["P","SPOT","MISSING"],events,**kwargs)
    def fail(*args,**kwargs):raise AssertionError("Unexpected original funding fallback")
    monkeypatch.setattr(P,"_python_funding_intervals",fail)
    actual,got_missing=P.aggregate_daily_funding(index,["P","SPOT","MISSING"],events,**kwargs)
    assert missing==got_missing==["MISSING"]
    pd.testing.assert_frame_equal(actual,expected,check_exact=True)
    np.testing.assert_allclose(actual["P"],[.004,0,.002,.003],atol=1e-15)


@pytest.mark.parametrize("has_cash",[False,True])
@pytest.mark.parametrize("assets",[3,8,17])
def test_signed_group_zero_net_and_cash_preparation(has_cash,assets):
    rng=np.random.default_rng(assets)
    n=25
    columns=[f"A{i}" for i in range(assets)]
    names=["Cash","Stocks"]
    ids=np.array([i%2 for i in range(assets)],dtype=np.int64)
    groups={col:names[g] for col,g in zip(columns,ids)}
    wa=rng.normal(.1,.3,(n,assets));ba=rng.normal(.1,.2,(n,assets));rr=rng.normal(.001,.01,(n,assets))
    wa[0]=0.;ba[0]=0.
    # Signed offsetting constituents in the same group: zero net weight
    # but nonzero contribution must survive grouping.
    wa[1,ids==0]=0.;wa[1,0]=.5;wa[1,2]=-.5
    ba[2,ids==0]=0.;ba[2,0]=.4;ba[2,2]=-.4
    p=1-wa.sum(1);b=1-ba.sum(1);pi=np.maximum(0.,1-np.maximum(wa,0).sum(1));bi=np.maximum(0.,1-np.maximum(ba,0).sum(1))
    rf=np.full(n,.0002);rf[0]=0.
    entries=[("Cash",False),("Stocks",False)]+([("Uninvested cash",True)] if has_cash else [])
    expected=R._python_group_attribution_inputs(pd.DataFrame(wa,columns=columns),pd.DataFrame(ba,columns=columns),pd.DataFrame(rr,columns=columns),columns,groups,entries,p,b,pi,bi,rf)
    actual=R._attribution_core.group_attribution_inputs(wa,ba,rr,ids,len(names),has_cash,p,b,pi,bi,rf)
    assert actual is not None
    for old,new in zip(expected,actual,strict=True):np.testing.assert_allclose(new,old,rtol=2e-12,atol=2e-14)
    assert actual[0][1,0]==0 and actual[2][1,0]!=0


def test_group_boundary_requests_legacy_and_invalid_inputs_refused():
    one=np.ones((1,1));zero=np.zeros(1)
    near=np.array([[1e-12]])
    assert R._attribution_core.group_attribution_inputs(near,one,one,np.array([0],dtype=np.int64),1,False,zero,zero,zero,zero,zero) is None
    with pytest.raises(ValueError,match="must align"):
        R._attribution_core.group_attribution_inputs(one,one,one,np.array([-1],dtype=np.int64),1,False,zero,zero,zero,zero,zero)
    with pytest.raises(ValueError,match="must align"):
        P._temporal_core.period_close_returns(one,np.array([-1],dtype=np.int64),1)
    with pytest.raises(ValueError,match="sorted"):
        P._temporal_core.funding_intervals(np.array([1,2],dtype=np.int64),np.array([2,1],dtype=np.int64),np.ones(2))

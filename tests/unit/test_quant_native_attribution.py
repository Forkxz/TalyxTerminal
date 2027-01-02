"""Differential original-vs-Rust Brinson-Fachler/Cariño linked attribution."""
import numpy as np
import pandas as pd
import pytest

from modules.quant.native import allocation_results as R

pytestmark = pytest.mark.skipif(R._attribution_core is None, reason="build native Quant extension first")


def fixture(days,groups,order):
    rng=np.random.default_rng(93+days+groups)
    wp=rng.normal(.12,.22,(days,groups))
    wb=rng.uniform(0.,.4,(days,groups))
    if days and groups:
        wp[0]=0.;wb[0]=0.
    if days>3 and groups:
        wp[2,0]=0.;wb[3,-1]=0.
    pg=rng.normal(.001,.01,(days,groups))
    bg=rng.normal(.001,.01,(days,groups))
    pc=wp*pg;bc=wb*bg
    if days>3 and groups:  # net-zero signed group can still contribute
        pc[2,0]=.0001;bc[3,-1]=.00013
    fee=rng.uniform(0.,0.0005,days)
    borrow=rng.uniform(0.,0.00001,days)
    margin=rng.uniform(0.,0.00002,days)
    bfee=rng.uniform(0.,0.0003,days)
    rp=pc.sum(1)-fee-borrow-margin
    rb=bc.sum(1)-bfee
    return tuple(np.array(x,order=order) for x in [wp,wb,pc,bc,pg,bg,rp,rb,bfee,fee,borrow,margin])


@pytest.mark.parametrize("shape",[(0,0),(0,3),(1,1),(8,2),(40,4),(250,7),(64,17)])
@pytest.mark.parametrize("order",["C","F"])
def test_linked_group_kernel_original_equivalence(shape,order):
    inputs=fixture(*shape,order)
    ref=R._python_link_attribution(*inputs)
    got=R._attribution_core.link_attribution(*inputs)
    assert got is not None
    for a,b in zip(ref,got,strict=True):
        np.testing.assert_allclose(b,a,rtol=2e-12,atol=2e-14)


@pytest.mark.parametrize("delta",[1e-10,1e-9])
def test_near_log_cancellation_requests_exact_original_fallback(delta):
    wp=np.ones((1,1))
    p=np.array([.01])
    b=np.array([.01+delta])
    zero=np.zeros(1)
    result=R._attribution_core.link_attribution(wp,wp,wp*p,wp*b,wp*p,wp*b,p,b,zero,zero,zero,zero)
    assert result is None


def test_native_bad_shapes_refused():
    inputs=list(fixture(5,2,"C"));inputs[-1]=np.zeros(4)
    with pytest.raises(ValueError,match="aligned group and daily shapes"):
        R._attribution_core.link_attribution(*inputs)


def test_original_brinson_alignment_costs_signed_and_native_no_fallback(monkeypatch):
    dates=pd.date_range("2025-01-01",periods=15)
    rng=np.random.default_rng(106)
    returns=pd.DataFrame(rng.normal(.001,.01,(15,3)),index=dates,columns=["A","B","C"])
    held=pd.DataFrame(np.tile([1.1,-.3,.2],(15,1)),index=dates,columns=returns.columns)
    benchmark=pd.DataFrame(np.tile([.4,.3,.3],(15,1)),index=dates,columns=returns.columns)
    held.iloc[0]=0;benchmark.iloc[0]=np.nan
    fees=pd.Series([.001]+[.0001]*14,index=dates)
    bfee=pd.Series([.0005]+[0.]*14,index=dates)
    borrow=pd.Series([0.]+[.00002]*14,index=dates)
    margin=pd.Series([0.]+[.00001]*14,index=dates)
    kwargs=dict(bench_weights=benchmark,costs_series=fees,benchmark_costs=bfee,borrow_costs=borrow,margin_interest=margin,cash_rate=.0002)
    groups={"A":"Core","B":"Core","C":"Other"}
    with monkeypatch.context() as patch:
        patch.setattr(R,"_attribution_core",None)
        expected=R.brinson(held,returns,groups,**kwargs)
    def fail(*args,**kwargs):
        raise AssertionError("Unexpected original fallback for ordinary aligned attribution")
    monkeypatch.setattr(R,"_python_link_attribution",fail)
    monkeypatch.setattr(R,"_python_group_attribution_inputs",fail)
    actual=R.brinson(held,returns,groups,**kwargs)
    assert actual["includesDayZero"] and actual["netOfCost"]
    for a,b in zip(expected["rows"],actual["rows"],strict=True):
        assert a["group"]==b["group"]
        for key in ("allocation","selection","interaction","total"):np.testing.assert_allclose(b[key],a[key],rtol=2e-12,atol=2e-14)
    for key,value in expected["total"].items():np.testing.assert_allclose(actual["total"][key],value,rtol=2e-12,atol=2e-14)
    assert actual["total"]["closureError"]<1e-14

"""Differential whole Multi-factor combination domain against original NumPy."""
import numpy as np
import pytest
from modules.quant.native.signal_engine import generators as G
from modules.quant.native.rank_core import ABI_VERSION

pytestmark=pytest.mark.skipif(G._combiner_core is None,reason="build native backend")
@pytest.mark.parametrize("shape",[(1,0,0),(1,8,1),(2,35,7),(3,35,8),(8,35,9),(9,35,1),(17,35,3),(129,35,2),(3,151,2)])
@pytest.mark.parametrize("weighting",["equal","rolling_ic","rolling_icir"])
@pytest.mark.parametrize("negative",["allow_flip","clip_zero"])
def test_combiner_exact(shape,weighting,negative):
    rng=np.random.default_rng(410)
    k,t,n=shape
    factors=rng.normal(size=shape)
    ics=rng.uniform(-1.,1.,size=(t,k))
    eligible=rng.random((t,n))>0.12
    factors[rng.random(shape)<0.17]=np.nan
    ics[rng.random((t,k))<0.15]=np.nan
    close=np.arange(t,dtype=np.int64)*5
    stl=close+rng.integers(-8,25,size=t)
    cfg=dict(lag=3,win=17,min_days=2,weighting=weighting,negative_ic=negative,cov_thresh=0.371)
    for settled in (None,stl):
        expected=G._python_combine_factor_domain(factors,ics,eligible,close,settled,**cfg)
        actual=G._combiner_core.combine_factors(factors,ics,eligible,close,settled,*cfg.values())
        assert actual is not None
        for a,b in zip(actual,expected): np.testing.assert_array_equal(a,b)
        for a,b in zip(G._combine_factor_domain(factors,ics,eligible,close,settled,**cfg),expected): np.testing.assert_array_equal(a,b)

def test_combiner_boundaries_and_no_lookahead(monkeypatch):
    factors=np.arange(2*20*3,dtype=float).reshape(2,20,3)
    ics=np.column_stack([np.linspace(-.5,.5,20),np.linspace(.4,-.4,20)])
    eligible=np.ones((20,3),bool)
    close=np.arange(20,dtype=np.int64)
    settlement=close+2
    cfg=dict(lag=3,win=7,min_days=2,weighting="rolling_icir",negative_ic="allow_flip",cov_thresh=.3)
    baseline=G._combine_factor_domain(factors,ics,eligible,close,settlement,**cfg)
    altered=ics.copy();altered[8:]=.99
    # At decision bar10 the last allowable IC index is7. No future IC may influence it.
    changed=G._combine_factor_domain(factors,altered,eligible,close,settlement,**cfg)
    np.testing.assert_array_equal(baseline[0][:11],changed[0][:11])
    np.testing.assert_array_equal(baseline[1][:11],changed[1][:11])
    # Native ordinary path must not use the original fallback.
    direct=G._combiner_core.combine_factors(factors,ics,eligible,close,settlement,*cfg.values())
    assert direct is not None
    monkeypatch.setattr(G,"_python_combine_factor_domain",lambda *a,**k:pytest.fail("unexpected ordinary NumPy fallback"))
    for a,b in zip(G._combine_factor_domain(factors,ics,eligible,close,settlement,**cfg),baseline):np.testing.assert_array_equal(a,b)

def test_combiner_explicit_boundary_fallback():
    f=np.ones((2,4,2));ics=np.full((4,2),.4);elig=np.ones((4,2),bool)
    close=np.arange(4,dtype=np.int64);f[1,2,0]=np.nan
    # Active weight coverage is exactly 0.5, original threshold is 0.5 minus epsilon.
    cfg=dict(lag=1,win=2,min_days=1,weighting="equal",negative_ic="allow_flip",cov_thresh=.5+1e-12)
    assert G._combiner_core.combine_factors(f,ics,elig,close,None,*cfg.values()) is None
    a=G._combine_factor_domain(f,ics,elig,close,None,**cfg)
    b=G._python_combine_factor_domain(f,ics,elig,close,None,**cfg)
    for x,y in zip(a,b):np.testing.assert_array_equal(x,y)
    bad=f.copy();bad[0,0,0]=1e101
    assert G._combiner_core.combine_factors(bad,ics,elig,close,None,*cfg.values()) is None
    assert G._combiner_core.abi_version()==ABI_VERSION==6

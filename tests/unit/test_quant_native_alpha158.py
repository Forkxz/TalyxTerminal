"""Full original/native Alpha158 structural feature fidelity, no benchmark."""
import numpy as np
import pytest

from modules.quant.native.signal_engine import alpha158 as A
from modules.quant.native import formula as F

pytestmark=pytest.mark.skipif(A._alpha_core is None,reason="build native feature bundle")

@pytest.mark.parametrize("shape",[(0,3),(1,1),(4,3),(5,1),(17,4),(60,2),(63,5),(90,7),(21,67)])
@pytest.mark.parametrize("missing",[False,True])
def test_structural_features_exact(shape,missing):
    rng=np.random.default_rng(440)
    c=np.array(rng.integers(80,120,size=shape)/3.,dtype=float)
    o=c+rng.integers(-2,3,size=shape)*.125
    h=np.maximum(o,c)+rng.integers(0,4,size=shape)*.5
    l=np.minimum(o,c)-rng.integers(0,4,size=shape)*.5
    v=rng.uniform(10.,10000.,size=shape)
    if missing:
        for arr in (o,h,l,c,v):arr[rng.random(shape)<.19]=np.nan
    names=[k for k in A.ALPHA158_NAMES if k in A._NATIVE_STRUCTURAL]
    for input_arrays in ((o,h,l,c,v),tuple(np.asfortranarray(x) for x in (o,h,l,c,v)),tuple(x[:,::-1] for x in (o,h,l,c,v))):
        expected=A._python_compute_slice(*input_arrays,set(names))
        result=A._alpha_core.alpha158_structural(*input_arrays[:4],names,F._bn is not None)
        assert result is not None
        assert set(result)==set(expected)==set(names)
        for k in names:np.testing.assert_array_equal(result[k],expected[k],err_msg=k)
        actual=A._compute_slice(*input_arrays,set(names))
        for k in names:np.testing.assert_array_equal(actual[k],expected[k],err_msg=k)

@pytest.mark.parametrize("missing",[False,True])
def test_full_157_dictionary_exact_and_subset(missing,monkeypatch):
    rng=np.random.default_rng(51)
    c=100.+rng.normal(size=(80,6)).cumsum(axis=0);o=c+rng.normal(0.,.5,size=c.shape)
    h=np.maximum(o,c)+.5;l=np.minimum(o,c)-.5;v=rng.uniform(100.,20000.,size=c.shape)
    if missing:c[12,2]=np.nan;o[4,1]=np.nan;h[31,3]=np.nan;l[39,0]=np.nan;v[7,4]=np.nan
    expected=A._python_compute_slice(o,h,l,c,v,None)
    actual=A.compute_alpha158(o,h,l,c,v)
    assert tuple(actual)==A.ALPHA158_NAMES and len(actual)==157
    for name in actual:np.testing.assert_array_equal(actual[name],expected[name],err_msg=name)
    names=["KMID","KUP","ROC10","RSV5","QTLU30","RANK5","IMIN20"]
    monkeypatch.setattr(A,"_python_compute_slice",lambda *a:pytest.fail("unexpected native structural fallback"))
    subset=A.compute_alpha158(o,h,l,c,v,only=names)
    assert tuple(subset)==tuple(name for name in A.ALPHA158_NAMES if name in names)
    for name in subset:np.testing.assert_array_equal(subset[name],expected[name],err_msg=name)

def test_structural_no_bottleneck_original_compatibility(monkeypatch):
    monkeypatch.setattr(A,"_bn",None);monkeypatch.setattr(F,"_bn",None)
    rng=np.random.default_rng(417); c=rng.integers(10,15,size=(63,4)).astype(float)
    o=c-.125;h=c+.5;l=c-.5;v=np.ones_like(c)
    c[3,1]=np.nan;h[6,2]=np.nan;l[1,1]=np.nan
    expected=A._python_compute_slice(o,h,l,c,v,A._NATIVE_STRUCTURAL)
    got=A.compute_alpha158(o,h,l,c,v,only=A._NATIVE_STRUCTURAL)
    for name in got:np.testing.assert_array_equal(got[name],expected[name],err_msg=name)

def test_extreme_and_negative_zero_fallback_original(monkeypatch):
    x=np.array([[0.],[-0.],[1.],[np.nan],[2.]])
    names=["KMID","RANK5","QTLU5","IMAX5"]
    assert A._alpha_core.alpha158_structural(x,x,x,x,names,True) is None
    expected=A._python_compute_slice(x,x,x,x,np.ones_like(x),set(names))
    actual=A.compute_alpha158(x,x,x,x,np.ones_like(x),only=names)
    for name in actual:np.testing.assert_array_equal(actual[name],expected[name])
    extreme=np.array([[1e101],[1e101]])
    assert A._alpha_core.alpha158_structural(extreme,extreme,extreme,extreme,names,True) is None

"""Whole rolling ML preparation native vs original NumPy path, no benchmark."""
from __future__ import annotations
import numpy as np
import pytest

from modules.quant.native.signal_engine import generators as G

pytestmark=pytest.mark.skipif(G._ml_core is None,reason="build native backend")

@pytest.mark.parametrize("length",[0,5,18,35,120,180])
@pytest.mark.parametrize("expanding",[False,True])
@pytest.mark.parametrize("val",[0,4])
@pytest.mark.parametrize("step",[1,5,13])
def test_rolling_splits_exact(length,expanding,val,step):
    rng=np.random.default_rng(441)
    dec=np.arange(length,dtype=np.int64)*3
    # Irregular settlement, including unobserved labels and nonmonotonic times.
    stl=dec+rng.integers(-2,15,size=length,dtype=np.int64)
    stl[::11]=np.iinfo(np.int64).max
    cfg=dict(train_bars=5,val_bars=val,test_bars=7,step_bars=step,expanding=expanding)
    actual=G.build_rolling_splits(dec,stl,**cfg)
    old=G._python_rolling_splits(dec,stl,train_bars=5,val_bars=val,test_bars=7,step=step,expanding=expanding)
    assert len(actual)==len(old)
    for a,b in zip(actual,old):
        for field in ("train_bars","val_bars","test_bars"):np.testing.assert_array_equal(getattr(a,field),getattr(b,field))
        for key in ("train_end_decision","train_max_settlement","val_first_decision","val_max_settlement","test_first_decision"):
            assert getattr(a,key)==getattr(b,key)
        G.assert_no_split_leakage(a,dec,stl)

def test_conservative_2d_settlement_and_ordinary_native_no_fallback(monkeypatch):
    dec=np.arange(80,dtype=np.int64)*5
    stl=np.column_stack([dec+2,dec+7])
    stl[2]=[-1,-1]
    collapsed=G._collapse_settlement_times(stl)
    assert collapsed[2]==np.iinfo(np.int64).max
    expected=G._python_rolling_splits(dec,collapsed,train_bars=12,val_bars=3,test_bars=7,step=4,expanding=True)
    monkeypatch.setattr(G,"_python_rolling_splits",lambda *a,**kw:pytest.fail("ordinary native split fallback"))
    got=G.build_rolling_splits(dec,stl,train_bars=12,val_bars=3,test_bars=7,step_bars=4,expanding=True)
    for a,b in zip(got,expected):
        np.testing.assert_array_equal(a.train_bars,b.train_bars)
        assert 2 not in a.train_bars
        assert a.train_max_settlement <= a.val_first_decision
    assert len(got)==len(expected)>0

@pytest.mark.parametrize("shape",[(0,4),(5,0),(1,1),(2,3),(9,4),(127,9),(128,8),(129,7),(257,5)])
def test_train_only_fit_transform_exact(shape):
    rng=np.random.default_rng(42)
    x=rng.normal(size=shape)
    if x.size:
        x[::3]=np.nan
        x[::7]=np.inf
        if shape[1]>1:x[:,1]=0.
        if shape[1]>2:x[:,2]=-0.
        if shape[1]>3:x[:,3]=2.;x[::13,3]=4.
    tests=(x,np.asfortranarray(x),x[::-1],x[:,::-1])
    for train in tests:
        expected=G.WindowPreprocessor()._fit_python(train)
        actual=G.WindowPreprocessor().fit(train)
        direct=G._ml_core.ml_fit_preprocessor(train)
        assert direct is not None
        for m,n in ((expected.medians_,actual.medians_),(expected.scales_,actual.scales_),
                    (expected.medians_,direct[0]),(expected.scales_,direct[1])):
            np.testing.assert_array_equal(m,n)
            np.testing.assert_array_equal(np.signbit(m),np.signbit(n))
        assert actual.fitted_samples_==expected.fitted_samples_==shape[0]
        later=rng.normal(size=(10,shape[1]))
        if later.size:
            later[0]=np.nan;later[1]=np.inf;later[2]=1e8
        native=actual.transform(later)
        python=expected._transform_python(later)
        np.testing.assert_array_equal(native,python)
        np.testing.assert_array_equal(np.signbit(native),np.signbit(python))

def test_train_fit_threshold_and_extreme_fallback(monkeypatch):
    train=np.array([[0.],[1e-12/1.4826],[2e-12/1.4826]])
    assert G._ml_core.ml_fit_preprocessor(train) is None
    direct=G.WindowPreprocessor()._fit_python(train)
    actual=G.WindowPreprocessor().fit(train)
    np.testing.assert_array_equal(actual.medians_,direct.medians_)
    np.testing.assert_array_equal(actual.scales_,direct.scales_)
    ordinary=np.array([[1.,2.],[2.,4.],[3.,6.]])
    original=G.WindowPreprocessor()._fit_python(ordinary)
    monkeypatch.setattr(G.WindowPreprocessor,"_fit_python",lambda *a:pytest.fail("unexpected fit fallback"))
    got=G.WindowPreprocessor().fit(ordinary)
    before=got.medians_.copy()
    transformed=got.transform(np.array([[1e8,np.nan],[2.,4.]]))
    np.testing.assert_array_equal(transformed,original._transform_python(np.array([[1e8,np.nan],[2.,4.]])))
    np.testing.assert_array_equal(got.medians_,before)
    assert G._ml_core.ml_fit_preprocessor(np.array([[1e101],[0.]])) is None

@pytest.mark.parametrize("shape",[(0,3,2),(3,0,2),(3,2,0),(9,5,3),(121,8,9)])
def test_fold_rows_exact_order_mask_and_layout(shape,monkeypatch):
    rng=np.random.default_rng(8)
    t,n,f=shape
    tensor=rng.normal(size=shape); labels=rng.normal(size=(t,n));mask=rng.random((t,n))>.4
    if tensor.size:tensor.flat[::5]=np.nan
    if labels.size:labels.flat[::7]=np.nan
    bars=np.array([t-1,0,t//2,0],dtype=np.int64) if t else np.empty(0,dtype=np.int64)
    for value in (tensor,np.asfortranarray(tensor),tensor[:,:,::-1]):
        expected=G._python_fold_rows(value,labels,mask,bars)
        direct=G._ml_core.ml_fold_rows(value,labels,mask,bars)
        actual=G._fold_rows(value,labels,mask,bars)
        for a,b,c in zip(expected,direct,actual):np.testing.assert_array_equal(a,b);np.testing.assert_array_equal(a,c)
    expected=G._python_fold_rows(tensor,labels,mask,bars)
    monkeypatch.setattr(G,"_python_fold_rows",lambda *a:pytest.fail("unexpected ordinary fold fallback"))
    for a,b in zip(G._fold_rows(tensor,labels,mask,bars),expected):np.testing.assert_array_equal(a,b)

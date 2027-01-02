"""Exact native/original SignalPanel economic labels and calendar differential."""
from __future__ import annotations

import numpy as np
import pandas as pd
import pytest

from modules.quant.native import metrics as M
from modules.quant.native.signal_engine.panel import SignalPanel
from tests.unit.test_quant_signal_alloc_review_fixes import _make_bars_and_info

pytestmark=pytest.mark.skipif(M.rank_backend()!="rust",reason="build Quant native research extension")


@pytest.mark.parametrize("shape",[(0,3),(5,0),(1,1),(7,3),(40,6),(61,9)])
def test_economic_prices_exact_numpy_pandas(shape):
    rng=np.random.default_rng(87)
    rc=rng.uniform(1.,100.,shape);ro=rc*.997
    mp=np.ones(shape);mv=np.ones(shape);fx=rng.uniform(.1,1.2,shape)
    if rc.size:
        rc.ravel()[::19]=np.nan;ro.ravel()[::17]=np.nan
        rc.ravel()[::29]=np.inf
    if shape[0]>3 and shape[1]>0:
        mp[3:,0]*=2.;mv[3:,0]*=2.
        if shape[1]>1:mp[5:,1]*=1.03
    with np.errstate(all="ignore"):
        units=mv/mv[:1]
        close=rc*units;opened=ro*units
        held=pd.DataFrame(close).ffill().to_numpy()
        dividends=np.zeros_like(close)
        dividends[1:]=np.nan_to_num(held[:-1])*(1-(mp[:-1]/mp[1:])*(mv[1:]/mv[:-1]))
        expected=close*fx,opened*fx,np.cumsum(dividends*fx,axis=0),held*fx
        got=M._rank_core.economic_prices(rc,ro,mp,mv,fx)
    for a,b in zip(got,expected,strict=True):np.testing.assert_array_equal(a,b)


@pytest.mark.parametrize("rows,cols",[(0,4),(1,1),(7,5),(52,6)])
@pytest.mark.parametrize("lag,holding",[(0,1),(1,5),(3,14),(200,1)])
def test_trade_schedule_calendar_active_and_physical_time_exact(rows,cols,lag,holding):
    rng=np.random.default_rng(1234)
    active=rng.random((rows,cols))>.35
    decision=np.arange(rows,dtype=np.int64)*1000+900
    physical=np.arange(rows,dtype=np.int64)[:,None]*1000+rng.integers(-500,1700,(rows,cols))
    entry=np.full((rows,cols),rows,dtype=np.int64);exit_=entry.copy()
    for j in range(cols):
        indices=np.flatnonzero(active[:,j])
        times=physical[indices,j]
        earliest=np.searchsorted(np.maximum.accumulate(times),decision)
        first=np.maximum(np.searchsorted(indices,np.arange(rows))+lag,earliest)
        dates=np.r_[indices,rows]
        entry[:,j]=dates[np.minimum(first,len(indices))]
        exit_[:,j]=dates[np.minimum(first+holding,len(indices))]
    got=M._rank_core.trade_schedule(active,physical,decision,lag,holding)
    np.testing.assert_array_equal(got[0],entry)
    np.testing.assert_array_equal(got[1],exit_)


@pytest.mark.parametrize("clock",["close_to_close","next_open_to_next_open","open_to_open"])
@pytest.mark.parametrize("delay,holding",[(0,1),(1,5),(2,9),(4,40)])
def test_actual_signal_panel_full_label_domain(clock,delay,holding):
    bars,info=_make_bars_and_info(n_days=60,cols=["A","B","C","D"],
        calendars=["XSHG","XNYS","24_7","XNYS"],delisted_at={"B":"2022-02-03"})
    # Different actual physical closes on a common cross-section, two split/
    # dividend factor sequences, missing/zero-volume observations.
    bars.loc[bars.column=="A",["knownAt","closeAt"]]-=9*3600000
    ticks=sorted(bars["label"].unique())
    split=(bars.column=="A")&(bars.label>=ticks[20])
    bars.loc[split,["mp","mv"]]*=2
    bars.loc[split,["close","open","high","low"]]*=.5
    bars.loc[(bars.column=="C")&(bars.label>=ticks[22]),"mp"]*=1.025
    bars=bars[~((bars.column=="C")&(bars.label==ticks[7]))].copy()
    bars.loc[(bars.column=="D")&(bars.label==ticks[10]),"open"]=np.nan
    bars.loc[(bars.column=="D")&(bars.label==ticks[15]),"volume"]=0
    panels=[SignalPanel.from_bars(bars.copy(),info) for _ in range(2)]
    for p in panels:
        p.fx[:]=np.linspace(.87,1.1,p.shape[0])[:,None]
        p._cache.clear()
    native,old=panels
    with np.errstate(all="ignore"):
        actual=native.economic_prices()
        reference=old._python_economic_prices()
        for a,b in zip(actual,reference,strict=True):np.testing.assert_array_equal(a,b)
        a=native.trade_schedule(clock,delay,holding)
        b=old._python_trade_schedule(clock,delay,holding)
        for x,y in zip(a,b,strict=True):np.testing.assert_array_equal(x,y)
        a=native.forward_returns(holding=holding,delay=delay,return_clock=clock)
        b=old._python_forward_returns(holding=holding,delay=delay,return_clock=clock)
        for x,y in zip(a,b,strict=True):np.testing.assert_array_equal(x,y)

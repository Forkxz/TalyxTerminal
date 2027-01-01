"""Actual original realized liquidation tick-only backend and Chart binding.
All tick/OHLC inputs are isolated synthetic events, not an exchange recording.
The optional profileWindow metadata is produced by the same backend calculation.
"""
import asyncio,json,math
from pathlib import Path
from types import SimpleNamespace
from tests.unit.chart.test_m4a_derivatives import (
    _make_feed,_AsyncStream,_perp_wire,_ns,_settle,_async_return,
    NativeDerivativesManager,IndicatorBinding,Outbox,T0,FIVE_MIN,
)
from modules.chart.backend.document import ChartDocument,drawing_group
from modules.chart.backend.flow_replay import bars_item
from modules.chart.backend.pine.visible import VIEW
from tests.unit.chart.fake_market import series_of

DEST=Path(__file__).parent/"fixtures"
REF={"source":"builtin","id":"realized_liquidations"}
N=50
times=[T0+i*FIVE_MIN for i in range(N)]
prices=[50000+350*math.sin(i*.24)+80*math.sin(i*.62) for i in range(N)]
hi=[p+70+(i%5)*17 for i,p in enumerate(prices)]
lo=[p-70-(i%3)*30 for i,p in enumerate(prices)]
# Two sides, event IDs and repeated tick, varying USD notionals, all real
# backend input schema and timestamps. Later replay events intentionally large.
ticks=[]
for i,t in enumerate(times):
    for j in range(5):
        p=round(prices[i]+(j-2)*72.5,1)
        size=round(.08+((i*3+j*5)%19)*.018,5)
        usd=round(p*size,2)
        if i>=30:usd*=3
        ticks.append((t+15_000+j*15_000,p,size,usd,"long" if (i+j)%3 else "short",f"e-{i}-{j}"))
ticks.append(ticks[4]) # same id/tuple, original backend must dedupe.
ticks.sort()
def tick_columns():
    return {"time":[_ns(t[0]) for t in ticks],"price":[str(t[1]) for t in ticks],
            "size":[str(t[2]) for t in ticks],"notionalUsd":[str(t[3]) for t in ticks],
            "side":[t[4] for t in ticks],"eventId":[t[5] for t in ticks]}
async def fixture(name,params,replay=False,visible=False):
    inst=_perp_wire()
    n=24 if replay else N
    async def read(req):
        # Even in replay return future underlying events; original backend
        # must enforce cutoff and original price binning.
        assert req["series"]["capability"]=="liquidations",req["series"]
        return {"columns":tick_columns(),"hasMoreBefore":False}
    stream=_AsyncStream([])
    market=SimpleNamespace(client=SimpleNamespace(read_series=read),subscribe=lambda *a,**kw:_async_return(stream))
    feed=_make_feed(inst,times[:n],timeframe="5m",closes_px=prices[:n],highs_px=hi[:n],lows_px=lo[:n],
        replay=replay,all_times=times,at=times[n-1]+FIVE_MIN-1 if replay else None,market=market)
    feed.has_more_before=False;feed.limit_reached=False;feed.is_filling=False
    feed.columns["open"]=[max(lo[i],min(hi[i],prices[i-1] if i else prices[i]-15)) for i in range(n)]
    doc=ChartDocument(id="realized-profile-"+name,instrument=inst,series=series_of(inst,"5m"),
        indicators=[{"id":"rl","definition":REF,"paneId":"price","params":params}])
    out=Outbox()
    flow=SimpleNamespace(current=True,replay=SimpleNamespace(feed=feed) if replay else None,
        _replay_transitioning=False,feed=feed,bindings={},replay_bindings={},out=out)
    bind=IndicatorBinding(flow,"rl",REF,params,replay=replay);bind.feed=feed
    (flow.replay_bindings if replay else flow.bindings)["rl"]=bind
    mgr=NativeDerivativesManager(market)
    frames=[{"type":"document","revision":1,"drawingGroup":drawing_group(doc),"document":doc.for_view()},
        {"type":"replay","active":replay,"at":times[n-1] if replay else None,"end":False},
        bars_item(feed,"replace",0,replay=replay)]
    try:
        p={**params}
        if visible:p[VIEW]={"left":times[0],"right":times[9]}
        indicator=await mgr.attach(feed,REF,p,bind)
        await _settle(60)
        frame=out.items[-1][1][0]
        assert frame["op"]=="replace" and frame["time"]==[] and frame["values"]=={}
        assert frame["profileRows"] and frame["profileDock"]==params["dock"],frame
        assert frame["profileWindow"]["cutoffMs"]==(feed.at if replay else None)
        frames.append(frame)
        if visible:
            assert indicator.on_view_changed({"left":times[0],"right":times[n-1]})
            await _settle()
            final=out.items[-1][1][0]
            assert final["profileRows"]!=frame["profileRows"] and final["profileWindow"]["endMs"]==times[n-1]+FIVE_MIN
            frames.append(final)
        # Verify real backend counters and exact USD totals exclude deduplicated
        # and future/out-of-range events (not a client recalculation).
        final=frames[-1]; win=final["profileWindow"]
        effective=min(win["endMs"],(win["cutoffMs"]+1) if replay else win["endMs"])
        expected={x[5]:x for x in ticks if win["startMs"]<=x[0]<effective}
        for side in ("long","short"):
            actual=sum(x[side+"Usd"] for x in final["profileRows"])
            assert abs(actual-sum(x[3] for x in expected.values() if x[4]==side))<.01
    finally:await mgr.aclose()
    p=DEST/("realized_profile_"+name+"_golden.ndjson")
    p.write_text("".join(json.dumps(f,separators=(",",":"),ensure_ascii=False)+"\n" for f in frames))
    print(name,n,"bars",len(frames[-1]["profileRows"]),"bins",frames[-1]["profileWindow"])
async def main():
    await fixture("left",{"rangeMode":"lookback_bars","lookbackBars":50,"rowCount":32,"dock":"left"})
    await fixture("right",{"rangeMode":"lookback_bars","lookbackBars":50,"rowCount":32,"dock":"right","long_color":"#E8598ACC","short_color":"#63D2FF99"})
    await fixture("visible",{"rangeMode":"visible","rowCount":32,"dock":"left"},visible=True)
    await fixture("replay",{"rangeMode":"lookback_bars","lookbackBars":50,"rowCount":32,"dock":"right"},replay=True)
asyncio.run(main())

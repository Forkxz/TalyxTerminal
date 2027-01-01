"""Actual NativeDerivativesManager + IndicatorBinding + ChartDocument/bars_item.
Synthetic OI/OHLC inputs only; no real exchange position or liquidation claims.
Run from repository root with PYTHONPATH="$PWD/sdk:$PWD".
"""
import asyncio, json, math
from pathlib import Path
from types import SimpleNamespace
from tests.unit.chart.test_m4a_derivatives import (
    _make_feed, _AsyncStream, _perp_wire, _ns, _settle, _async_return,
    NativeDerivativesManager, IndicatorBinding, Outbox, T0, FIVE_MIN,
)
from tests.unit.chart.fake_market import series_of
from modules.chart.backend.document import ChartDocument, drawing_group
from modules.chart.backend.flow_replay import bars_item

DEST=Path(__file__).parent/"fixtures"
REF={"source":"builtin","id":"liquidation_heatmap"}
N=43
times=[T0+i*FIVE_MIN for i in range(N)]
prices=[50000.+900*math.sin(i*.32)+1000*math.sin(i*.095)+i*9 for i in range(N)]
qty=[1000.+i*35+(i%8)*60 for i in range(N)]
# Deterministic synthetic feed, including negative OI steps, sweeps, and both sides.
hi=[p+180+(i%7)*38 for i,p in enumerate(prices)]
lo=[p-180-(i%5)*45 for i,p in enumerate(prices)]
vol=[100.+i%8*15 for i in range(N)]

async def fixture(mode, replay=False):
    inst=_perp_wire()
    start=22 if replay else N-1
    stream=_AsyncStream([])
    def oi_columns(indices):
        return {"time":[_ns(times[i]) for i in indices],
                "value":[str(qty[i]) for i in indices],
                "valueQuote":[str(qty[i]*prices[i]) for i in indices]}
    async def read(req):
        if req["series"]["capability"]=="open_interest":
            # Replay intentionally receives full underlying OI, backend must
            # enforce the actual revealed bar-close cutoff.
            return {"columns":oi_columns(range(N if replay else start)),"hasMoreBefore":False}
        return {"columns":{"time":[]},"hasMoreBefore":False}
    market=SimpleNamespace(client=SimpleNamespace(read_series=read),
        default_series=lambda i,tf:{"capability":"ohlcv","timeframe":tf},
        span=lambda *a,**k:_async_return({"columns":{"time":[]}}),
        subscribe=lambda i,s,w:_async_return(stream))
    feed=_make_feed(inst,times[:start],timeframe="5m",closes_px=prices[:start],
        highs_px=hi[:start],lows_px=lo[:start],volumes=vol[:start],market=market,
        replay=replay,all_times=times,at=times[start-1]+FIVE_MIN-1 if replay else None)
    feed.has_more_before=False;feed.limit_reached=False;feed.is_filling=False
    feed.columns["open"]=[max(lo[i],min(hi[i],prices[i-1] if i else prices[i]-20)) for i in range(start)]
    params={"scope":"venue","lookback":"24h","color_mode":mode,"mmr":0.005}
    doc=ChartDocument(id="liquidation-heatmap-golden",instrument=inst,series=series_of(inst,"5m"),
        indicators=[{"id":"lh","definition":REF,"paneId":"price","params":params}])
    out=Outbox()
    flow=SimpleNamespace(current=True,replay=SimpleNamespace(feed=feed) if replay else None,
        _replay_transitioning=False,feed=feed,bindings={},replay_bindings={},out=out)
    bind=IndicatorBinding(flow,"lh",REF,params,replay=replay);bind.feed=feed
    (flow.replay_bindings if replay else flow.bindings)["lh"]=bind
    mgr=NativeDerivativesManager(market)
    frames=[{"type":"document","revision":1,"drawingGroup":drawing_group(doc),"document":doc.for_view()},
        {"type":"replay","active":replay,"at":times[start-1] if replay else None,"end":False},
        bars_item(feed,"replace",0,replay=replay)]
    try:
        indicator=await mgr.attach(feed,REF,params,bind)
        await _settle(60)
        # Capture the real forwarded grid, not a handbuilt native indicator.
        initial=out.items[-1][1][0]
        assert initial["heatmapGrid"]["columns"] and initial["op"]=="replace"
        assert initial["heatmapGrid"]["colorMode"]==mode
        if replay: assert max(c["time"] for c in initial["heatmapGrid"]["columns"])<=times[start-1]
        frames.append(initial)
        i=start
        if not replay:
            stream.push({"type":"append","columns":oi_columns([i])})
            await _settle()
        for k,v in {"time":times[i],"closeTime":times[i]+FIVE_MIN,"open":max(lo[i],min(hi[i],prices[i-1])),
                    "high":hi[i],"low":lo[i],"close":prices[i],"volume":vol[i]}.items():
            feed.columns[k].append(v)
        if replay:feed.at=times[i]+FIVE_MIN-1
        frames.append(bars_item(feed,"append",i,replay=replay))
        indicator.on_appended(feed,1);await _settle()
        latest=out.items[-1][1][0]
        assert latest["op"]=="replace" and latest["heatmapGrid"]["columns"][-1]["time"]==times[i]
        assert latest["heatmapGrid"]!=initial["heatmapGrid"]
        frames.append(latest)
        if replay:frames.append({"type":"replay","active":True,"at":times[i],"end":False})
    finally:
        await mgr.aclose()
    name="liquidation_heatmap_replay" if replay else "liquidation_heatmap_"+mode
    p=DEST/(name+"_golden.ndjson")
    p.write_text("".join(json.dumps(f,separators=(",",":"),ensure_ascii=False)+"\n" for f in frames))
    print(name, "initial",len(initial["heatmapGrid"]["columns"]),"final",len(latest["heatmapGrid"]["columns"]),
          "cells",sum(len(c["levels"]) for c in latest["heatmapGrid"]["columns"]))

async def main():
    await fixture("bipolar");await fixture("intensity");await fixture("bipolar",replay=True)
asyncio.run(main())

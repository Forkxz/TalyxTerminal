"""Original native LiquidationFlowInstance frames, NOT PyneCore.
Synthetic periodic Market input through the actual NativeDerivativesManager.
Run from repo root with repo Python deps: PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_liquidation_golden.py
"""
import asyncio
import json
from pathlib import Path
from types import SimpleNamespace
from tests.unit.chart.test_m4a_derivatives import (
    _make_feed, _AsyncStream, _perp_wire, _ns, _settle, _async_return,
    NativeDerivativesManager, T0, FIVE_MIN,
)
from tests.unit.chart.fake_market import BTC, series_of

DEST=Path(__file__).parent/"fixtures"/"liquidation_golden.ndjson"

async def main():
    times=[T0+i*FIVE_MIN for i in range(160)]
    # One coverage gap, an explicit zero and both positive/negative net values.
    rows=[i for i in range(160) if i%13!=3 or i==159]
    shorts=[float((i%9)*1000) for i in rows]
    longs=[float(((i+3)%7)*1500) for i in rows]
    prices=[100.+(i%31)*0.7+i*0.09 for i in range(160)]
    inst=_perp_wire()
    entries=[]
    for layout in ("stacked","mirrored"):
        stream=_AsyncStream([{"type":"replace","page":{
            "columns":{"time":[_ns(times[i]) for i in rows],"longUsd":longs,"shortUsd":shorts},
            "fill":{"state":"done","problem":None},"hasMoreBefore":False
        }}])
        market=SimpleNamespace(subscribe=lambda i,s,w: _async_return(stream),client=SimpleNamespace())
        feed=_make_feed(inst,times,market=market)
        mgr=NativeDerivativesManager(market)
        out=[]
        try:
            indicator=await mgr.attach(feed,{"source":"builtin","id":"liquidation_flow"},{"scope":"venue","layout":layout},out.append)
            await _settle()
            # Initial empty / subsequent real rows may both be emitted. Capture
            # the manager's actual canonical replace output, not handbuilt meta.
            assert indicator.output is not None, out
            frame=indicator.replace()
            assert frame["values"]["short_liq"][:4]==[0.,1000.,2000.,None], frame
            assert frame["values"]["long_liq"][3] is None
            assert frame["values"]["net_liq"][0]==-4500.
            entries.append({"type":"indicator","instanceId":layout,"replay":False,**frame})
        finally:
            await mgr.aclose()
    assert entries[0]["meta"][0]["stackWith"]=="long_liq"
    assert entries[1]["meta"][1]["invert"] is True
    doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
        "id":"liquidation-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
        "series":series_of(BTC,"5m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
        "panes":[{"id":"price","height":2.},{"id":"stacked","height":1.},{"id":"mirrored","height":1.}],
        "indicators":[{"id":name,"paneId":name,"visible":True} for name in ("stacked","mirrored")]}}
    price={"type":"bars","op":"replace","replay":False,"time":times,"closeTime":[t+FIVE_MIN for t in times],"open":prices,
           "high":[p+0.7 for p in prices],"low":[p-0.6 for p in prices],
           "close":[p+0.2 for p in prices],"volume":[i%17+1. for i in range(160)]}
    DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*entries]))
    print("Actual liquidation worker metadata:",[x["meta"] for x in entries])
asyncio.run(main())

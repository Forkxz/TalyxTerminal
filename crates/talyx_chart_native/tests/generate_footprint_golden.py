"""Synthetic isolated Market aggregation, real public result and session schemas.
Addresses/identities are fixture scope metadata, not a live Host authorization.
Only actual Market kernels derive exchange-side and explicitly inferred rows.
"""
import json
from pathlib import Path
import numpy as np
from modules.market.backend.microstructure_calc import build_footprint_bars, build_footprint_bars_from_ohlcv
from modules.market.backend.public_results import FootprintResult
from modules.market.backend.models import FootprintSessionItem1, FootprintSessionItem2, FootprintSessionItem3
from modules.chart.backend.document import ChartDocument
from tests.unit.chart.fake_market import BTC, series_of

DEST=Path(__file__).parent/"fixtures"
BASE=1767225600000
NS=1_000_000
TF=300_000
STEP=0.5
N=14
def enc(x):return json.dumps(x,allow_nan=False,separators=(",",":"))
def build(i,variant="full"):
    t=(BASE+i*TF)*NS
    anchor=100+((i*5)%9)-4
    prices=[anchor,anchor-.5,anchor-1,anchor-.5,anchor,anchor+.5,anchor+1,anchor+1.5,
            anchor+1,anchor+.5,anchor,anchor-.5,anchor,anchor+.5]
    sides=[-1,1,-1,-1,1,1,-1,1,1,-1,1,-1,1,1]
    sizes=[9+i%4,11,5,12,18+i,4,7,23,14,9,2,4,11,15]
    if variant=="partial":
        prices,sides,sizes=[anchor,anchor],[1,-1],[2,1]
    if variant=="forming":
        prices,sides,sizes=prices[:8],sides[:8],sizes[:8]
    if variant=="revised":
        prices.append(anchor+2.);sides.append(1);sizes.append(31)
    times=[t+(j+1)*5_000_000_000 for j in range(len(prices))]
    trades={"time":np.asarray(times,np.int64),"price":np.asarray(prices,np.float64),
            "size":np.asarray(sizes,np.float64),"side":np.asarray(sides,np.int8)}
    return build_footprint_bars(np.asarray([t],np.int64),np.asarray([t+TF*NS],np.int64),trades,
                                price_step=STEP,imbalance_ratio=3.,min_run=3)[0]
def inferred(i):
    t=(BASE+i*TF)*NS
    anchor=100+((i*5)%9)-4
    o=[anchor,anchor+.5,anchor-.5,anchor+1,anchor+.5]
    c=[anchor+.5,anchor-.5,anchor+1,anchor+.5,anchor+1.5]
    h=[max(a,b)+.5 for a,b in zip(o,c)];l=[min(a,b)-.5 for a,b in zip(o,c)]
    sb={"time":np.asarray([t+j*60_000_000_000 for j in range(5)],np.int64),
        "open":np.asarray(o),"high":np.asarray(h),"low":np.asarray(l),"close":np.asarray(c),"volume":np.asarray([30.,40.,60.,25.,18.])}
    return build_footprint_bars_from_ohlcv(np.asarray([t],np.int64),np.asarray([t+TF*NS],np.int64),sb,
                                          price_step=STEP,imbalance_ratio=3.,min_run=3)[0]
def main():
    full=[build(i) for i in range(N)]
    full[8]=inferred(8)
    full[-1]=build(N-1,"revised")
    doc=ChartDocument.model_validate({"id":"footprint-golden","instrument":BTC,"series":series_of(BTC,"5m"),"chartType":"footprint",
      "projection":{},"display":{"appearance":{"up":"#26A69A","down":"#EF5350"},"footprint":{"mode":"auto","cluster":"bidAsk","step":STEP,"poc":True,"stacked":True,"showCandle":True}},
      "panes":[{"id":"price","height":1.}],"indicators":[],"drawings":{}}).model_dump(mode="json")
    scope={"chartId":doc["id"],"instrumentId":doc["instrument"]["instrumentId"],"seriesId":doc["series"]["seriesId"],"timeframe":"5m",
           "sessionScope":doc["series"]["sessionScope"],"mode":"auto","requestedStep":STEP,
           "imbalanceRatio":3.0,"minImbalanceRun":3}
    def wrap(kind,payload,generation=1):return {"generation":generation,"scope":scope,"kind":kind,"payload":payload}
    def result(bars):
        return FootprintResult.model_validate({"symbol":BTC["symbol"],"instrumentId":scope["instrumentId"],"timeframe":"5m","priceStep":STEP,
          "sideKind":"inferred" if any(b["sideKind"]=="inferred" for b in bars) else "exchange","bars":bars}).model_dump(mode="json")
    def session(model,**item):return wrap("session",model.model_validate(item).model_dump(mode="json"))
    # Range gives complete older records, one intentionally incomplete trade
    # window (bar 4), no data for bar 5, and a genuine OHLCV-inferred bar 8.
    older=[b for i,b in enumerate(full[:10]) if i not in (4,5)]
    older.append(build(4,"partial"))
    older.sort(key=lambda b:int(b["time"]))
    frames=[wrap("reset",None),wrap("range",result(older)),
            session(FootprintSessionItem1,type="snapshot",bars=[*full[10:13],build(13,"forming")],sideKind="exchange",priceStep=STEP),
            session(FootprintSessionItem2,type="bar",bar=full[13],closed=True,priceStep=STEP),
            # Late history must not overwrite a newer stream bar.
            wrap("range",result([build(13,"forming")])),
            session(FootprintSessionItem3,type="status",state="subscribed",problem=None)]
    chart={"type":"document","revision":1,"drawingGroup":"golden","document":doc}
    price={"type":"bars","op":"replace","replay":False,"priceFormat":{"precision":2,"minMove":.01}}
    for k in ("time","closeTime","open","high","low","close","volume"):
        price[k]=[int(b[k])//NS if k in ("time","closeTime") else b[k] for b in full]
    (DEST/"footprint_chart_fixture.ndjson").write_text(enc(chart)+"\n"+enc(price)+"\n")
    for cluster,suffix in [("delta","delta"),("profile","profile"),("deltaProfile","delta_profile")]:
        other=json.loads(enc(chart))
        other["document"]["display"]["footprint"]["cluster"]=cluster
        (DEST/f"footprint_{suffix}_chart_fixture.ndjson").write_text(enc(other)+"\n"+enc(price)+"\n")

    (DEST/"footprint_market_golden.ndjson").write_text("".join(enc(v)+"\n" for v in frames))
    print("Original Market aggregation:",len(full),"canonical bars,",len(older),"range records, 4 session snapshot, actual close delta, late range overlap; incomplete, missing and inferred distinctly present.")
if __name__=="__main__":main()

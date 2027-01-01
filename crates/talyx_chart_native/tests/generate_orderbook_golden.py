"""Actual isolated Market store write/bin/read -> public series page, actual
AuxSession replace + crypto book_row, validated original session DTOs.
Synthetic depth only, deterministic fixture times; no network or credentials.
"""
import asyncio,json,math,tempfile
from pathlib import Path
from types import SimpleNamespace
from modules.market.backend.app import Market
from modules.market.backend.common import NS
from modules.market.backend.sources.base import Source,coverage,row
from modules.market.backend.sources.crypto_live import book_row
from modules.market.backend.live_aux import AuxSession
from modules.market.backend.models import SeriesPage,SessionItem1,SessionItem3,SessionItem4
from modules.chart.backend.document import ChartDocument,drawing_group
from vocabulary.instruments import MarketInstrument,market_data_series,ohlcv_series
DEST=Path(__file__).parent/"fixtures"
BASE=1767225600000
MIN=60_000
N=48
STEP=.5
def enc(x):return json.dumps(x,allow_nan=False,separators=(",",":"),sort_keys=True)
class MockBook(Source):
    id="mockbook"
    descriptor={"name":"MockBook","sourceIds":["mockbook"],"kinds":["order_book"],"assetClasses":["crypto"],"credentials":"none","paid":False,"supports":["live"]}
    async def describe(self,source_id):
        return coverage([row({"venues":["mockbook"],"assetClasses":["crypto"]},"order_book",[("1m","2020-01-01",1440)],live="realtime")],concurrency=2,rpm=None)
def levels(i,variant=0):
    mid=100.+2*math.sin(i/5)+.07*i
    bids=[[round(mid-.17-j*.34,3),round(1.+((j*3+i+variant)%11)*.75+((j==7)*12),3)] for j in range(20)]
    asks=[[round(mid+.19+j*.35,3),round(1.+((j*4+i+variant)%13)*.68+((j==9)*11),3)] for j in range(20)]
    return bids,asks
def dto(model,payload):return model.model_validate(payload).model_dump(mode="json")
async def main():
    with tempfile.TemporaryDirectory() as d:
        market=Market(None,Path(d),sources=[])
        market.registry.add(MockBook(market));await market.registry.refresh("mockbook")
        try:
            iid=market.identity.upsert_contracts("mockbook",[{"venueId":"mockbook","symbol":"BTC/USDT","displaySymbol":"BTC/USDT","base":"BTC","quote":"USDT","marketType":"spot","assetClass":"crypto","name":"BTC","active":True,"calendarId":"24_7"}])[0]
            rec=market.identity.record(iid);inst=MarketInstrument.from_wire(rec)
            ob=market_data_series(inst,"order_book",timeframe="1m")
            # Genuine recorded 1-minute bucket snapshots (two missing minutes).
            for i in range(N):
                if i in (9,22,46):continue
                bid,ask=levels(i)
                market.microstructure.write_order_book_snapshot(rec,(BASE+i*MIN+20_000)*1_000_000,bid,ask,price_step=STEP,source="mockbook")
            recorded=market.microstructure.read_order_book(rec,BASE*1_000_000,(BASE+N*MIN)*1_000_000)
            assert len(recorded)==N-3
            async def page(a,b):
                return dto(SeriesPage,await market.public.series({"instrumentId":iid,"series":ob.to_dict(),
                    "start":str((BASE+a*MIN)*1_000_000),"end":str((BASE+b*MIN-1)*1_000_000),"limit":5000,"fill":"none"}))
            older=await page(0,46);late=await page(47,48)
            assert len(older["columns"]["time"])==44 and len(late["columns"]["time"])==1,older["columns"].keys()
            assert "levels" in older["columns"]
            # Exact actual AuxSession replace page from original latest observation.
            aux=AuxSession(SimpleNamespace(market=market),("fixture",),rec,ob,"production",50,50,"mockbook")
            bids,asks=levels(46)
            aux.latest=book_row({"timestamp":BASE+46*MIN+13_000,"bids":bids,"asks":asks},50)
            snap=dto(SessionItem1,{"type":"replace","page":await aux.build_replace()})
            updates=[]
            for i,delta,variant in [(46,46_000,3),(47,17_000,1),(47,49_000,5)]:
                b,a=levels(i,variant);t=BASE+i*MIN+delta
                book=book_row({"timestamp":t,"bids":b,"asks":a},50)
                # Exact SessionItem3 schema, receipt timestamp is deterministic fixture metadata.
                updates.append(dto(SessionItem3,{"type":"update","row":book,"receivedAt":str((t+250)*1_000_000)}))
            status=dto(SessionItem4,{"type":"status","state":"live","problem":None,"since":str((BASE+46*MIN)*1_000_000)})
            series=ohlcv_series(inst,"5m").to_dict()
            doc=ChartDocument(id="orderbook-golden",instrument=rec,series=series,
                indicators=[{"id":"depth-heatmap","definition":{"source":"builtin","id":"liquidity_heatmap"},"paneId":"price","visible":True,"params":{"price_step":STEP,"intensity":1.0}}])
            # Twelve real canonical chart price bars from independent synthetic OHLC input.
            count=10
            tt=[BASE+i*5*MIN for i in range(count)]
            pp=[100.+2*math.sin(i)+i*.35 for i in range(count)]
            oo=[pp[0]-.5,*pp[:-1]]
            bars={"type":"bars","op":"replace","replay":False,"priceFormat":{"precision":2,"minMove":.01},
                "time":tt,"closeTime":[t+5*MIN for t in tt],"open":oo,"high":[max(o,p)+1.5 for o,p in zip(oo,pp)],
                "low":[min(o,p)-1.5 for o,p in zip(oo,pp)],"close":pp,"volume":[40+i*5 for i in range(count)]}
            chart={"type":"document","revision":1,"drawingGroup":drawing_group(doc),"document":doc.for_view()}
            scope={"chartId":doc.id,"instrumentId":iid,"chartSeriesId":series["seriesId"],"chartTimeframe":"5m",
                   "sessionScope":series["sessionScope"],"orderBookSeries":ob.to_dict(),"historical":True,"live":True,"replayCutoff":None}
            def wrap(kind,payload):return {"generation":1,"scope":scope,"kind":kind,"payload":payload}
            frames=[wrap("reset",None),wrap("history",older),wrap("session",snap),*[wrap("session",u) for u in updates],wrap("history",late),wrap("session",status)]
            (DEST/"orderbook_market_golden.ndjson").write_text("".join(enc(f)+"\n" for f in frames))
            (DEST/"orderbook_chart_fixture.ndjson").write_text(enc(chart)+"\n"+enc(bars)+"\n")
            # Full actual public page includes buckets after the replay clock:
            # native must conservatively omit the still-open recorded minute.
            replay_scope={**scope,"live":False,"replayCutoff":tt[5]}
            def replay_wrap(kind,payload):return {"generation":1,"scope":replay_scope,"kind":kind,"payload":payload}
            replay_frames=[replay_wrap("reset",None),replay_wrap("history",await page(0,N))]
            replay_bars={**bars,"replay":True}
            for k in ("time","closeTime","open","high","low","close","volume"):replay_bars[k]=bars[k][:6]
            (DEST/"orderbook_replay_market_golden.ndjson").write_text("".join(enc(f)+"\n" for f in replay_frames))
            (DEST/"orderbook_replay_chart_fixture.ndjson").write_text(enc(chart)+"\n"+enc({"type":"replay","active":True,"at":tt[5],"end":False})+"\n"+enc(replay_bars)+"\n")
            print("stored",len(recorded),"historical",len(older["columns"]["time"]),"session replace",len(snap["page"]["columns"]["time"]),"updates",len(updates),"late",len(late["columns"]["time"]))
        finally: await market.close()
asyncio.run(main())

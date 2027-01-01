"""Original Market declarations/worker, isolated synthetic source only.
Copied as fixture module entry by the explicit disposable lab. No real source,
external egress, recording, credentials, or Market implementation copied.
"""
from __future__ import annotations
import asyncio
import json
from pathlib import Path
import numpy as np
from modules.market.backend import app,bars
from modules.market.backend.common import NS,now_ns
from modules.market.backend.entry import module  # real declarations and handlers
from modules.market.backend.sources.base import Source,History,coverage,row
from modules.market.backend.store import SeriesKey
from tests.fixtures.market.replay import ReplayEgress
from vocabulary.instruments import MarketInstrument,market_data_series

class MockBook(Source):
    id="mockbook"
    descriptor={"name":"MockBook fixture","sourceIds":["mockbook"],"kinds":["bars","order_book"],
        "assetClasses":["crypto"],"credentials":"none","paid":False,"supports":["history","live"]}
    async def describe(self,source_id):
        scope={"venues":["mockbook"],"assetClasses":["crypto"]}
        return coverage([row(scope,"bars",[("1m","2020-01-01",1440)],live="realtime"),
            row(scope,"order_book",[("1m","2020-01-01",1440)],live="realtime")],concurrency=2,rpm=None)
    async def history(self,source_id,target,kind,timeframe,price_basis,start,end,archive=None):
        if kind!="bars":
            (self.market.root/"unexpected-book-provider-fetch").write_text(str(kind))
            raise AssertionError("No order-book provider fetching in this fixture")
        return History(bars.window(self.market.synthetic_bars,start,end))
    async def live(self,source_id,target,kind,timeframe,price_basis,depth=None):
        if kind!="bars":
            (self.market.root/"unexpected-book-provider-live").write_text(str(kind))
            raise AssertionError("No live order-book provider in this fixture")
        yield {"type":"subscribed"}
        await asyncio.Event().wait()

class FixtureMarket(app.Market):
    def __init__(self,ctx,root,**options):
        assert any(part.startswith("talyx-native-market-") for part in root.parts), "disposable fixture only"
        super().__init__(ctx,root,egress=ReplayEgress(),sources=[],**options)
        self.registry.add(MockBook(self))
    async def start(self,*,load_catalogs=True):
        await super().start(load_catalogs=False)
        iid=self.identity.upsert_contracts("mockbook",[{"venueId":"mockbook","symbol":"BTC/USDT",
            "displaySymbol":"BTC/USDT","base":"BTC","quote":"USDT","marketType":"spot",
            "assetClass":"crypto","name":"BTC","active":True,"calendarId":"24_7"}])[0]
        rec=self.identity.record(iid)
        base=now_ns()//(60*NS)*(60*NS)-10*60*NS
        times=np.arange(base,base+8*60*NS,60*NS,dtype=np.int64)
        px=np.arange(100.,108.)
        self.synthetic_bars={"time":times,"close_time":times+60*NS,"open":px,"high":px+1,
            "low":px-1,"close":px+.25,"volume":np.full(8,10.)}
        self.store.write(SeriesKey(iid,"ohlcv","last","continuous","1m"),self.synthetic_bars,
            source="mockbook",fetched=[(base,base+8*60*NS)])
        # Original Market writer creates two recorded order-book buckets in the
        # same historical closed-bar window; no external source/recording job.
        for i in (0,1):
            self.microstructure.write_order_book_snapshot(rec,base+i*60*NS+20*NS,
                [[100.+i,3.]],[[101.+i,4.]],price_step=.5,source="mockbook")
        ob=market_data_series(MarketInstrument.from_wire(rec),"order_book",timeframe="1m").to_dict()
        (self.root/"native-market-fixture-scope.json").write_text(json.dumps({"instrumentId":iid,
            "series":ob,"start":str(base),"end":str(base+2*60*NS-1)}))

app.Market=FixtureMarket

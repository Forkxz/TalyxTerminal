"""Derived adapter scope metadata from actual Stage26 Market payloads.
None of the recorded/raw Market payloads are changed.
"""
import json
from pathlib import Path
from vocabulary.instruments import MarketInstrument,ohlcv_series
from modules.chart.backend.document import ChartDocument,drawing_group
DEST=Path(__file__).parent/"fixtures"
def rows(name):return [json.loads(l) for l in (DEST/name).read_text().splitlines()]
def write(name,frames): (DEST/name).write_text("".join(json.dumps(f,sort_keys=True,separators=(",",":"),allow_nan=False)+"\n" for f in frames))
for suffix in ("","replay_"):
    f=rows(f"orderbook_{suffix}market_golden.ndjson")
    for e in f:e["scope"]["dom"]=True
    write(f"dom_{suffix}market_golden.ndjson",f)
# DOM must not require a visible liquidity indicator, or an intraday chart.
chart,bars=rows("orderbook_chart_fixture.ndjson")
inst=MarketInstrument.from_wire(chart["document"]["instrument"])
series=ohlcv_series(inst,"1d").to_dict()
doc=ChartDocument(id="dom-daily-golden",instrument=chart["document"]["instrument"],series=series,indicators=[])
start=bars["time"][0]
daily={"type":"bars","op":"replace","replay":False,"priceFormat":bars["priceFormat"],
 "time":[start],"closeTime":[start+86_400_000],"open":[bars["open"][0]],"high":[max(bars["high"])],
 "low":[min(bars["low"])],"close":[bars["close"][-1]],"volume":[sum(bars["volume"])]}
write("dom_daily_chart_fixture.ndjson",[{"type":"document","revision":1,"drawingGroup":drawing_group(doc),"document":doc.for_view()},daily])
raw=rows("orderbook_market_golden.ndjson")
for f in raw:
    f["scope"].update(dom=True,chartId=doc.id,chartSeriesId=series["seriesId"],chartTimeframe="1d",sessionScope=series["sessionScope"])
write("dom_daily_market_golden.ndjson",raw)
print("DOM+heatmap, replay and independent daily DOM scope; original Market payloads retained")

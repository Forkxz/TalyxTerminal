"""Produce the original patched Talyx worker's candle and OHLC bar output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_ohlc_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_ohlc_golden.ndjson"
SCRIPTS = {
    "candles": '''
        """@pyne"""
        from pynecore.lib import bar_index, close, color, display, high, low, na, open, plotcandle, plotshape, location, shape, size, script
        @script.indicator("OHLC candles", overlay=False)
        def main():
            v = close - 100.
            plotcandle(open-100., high-100., low-100., na if bar_index % 13 == 0 else v, "Dynamic Candles", color=na if bar_index % 4 == 0 else (color.red if bar_index % 2 else color.green), wickcolor=na if bar_index % 8 == 0 else color.orange, bordercolor=na if bar_index % 8 == 0 else color.blue, show_last=72, precision=2)
            plotcandle(open-90., high-90., low-90., close-90., "Wick Only", color=na, wickcolor=color.purple, bordercolor=na, show_last=30)
            plotcandle(open-95., high-95., low-95., close-95., "Unnamed Body", wickcolor=color.yellow if bar_index % 2 else color.teal, show_last=16)
            plotcandle(open-86., high-86., low-86., close-86., "All NA", color=na, wickcolor=na, bordercolor=na, show_last=20)
            plotcandle(open+.5, high+.5, low+.5, close+.5 if bar_index % 17 == 0 else na, "Forced Candles", color=color.fuchsia, wickcolor=color.white, bordercolor=color.fuchsia, show_last=60, force_overlay=True)
            plotshape(bar_index % 13 == 1, "Local Mark", style=shape.circle, location=location.abovebar, color=color.yellow, size=size.tiny, show_last=35)
    ''',
    "bars": '''
        """@pyne"""
        from pynecore.lib import bar_index, close, color, display, format, high, low, na, open, plotbar, script
        @script.indicator("OHLC bars", overlay=False)
        def main():
            plotbar(open-100., high-100., low-100., na if bar_index % 11 == 0 else close-100., "Dynamic Bars", color=na if bar_index % 5 == 0 else (color.aqua if bar_index % 2 else color.orange), show_last=80, format=format.percent, precision=1)
            plotbar(open-90., high-90., low-90., close-90., "Static Bars", color=color.purple, show_last=40, format=format.volume)
            plotbar(open-85., high-85., low-85., close-85., "Hidden Bars", color=na, show_last=30)
            plotbar(open-50., high-50., low-50., close-50., "Data Only", display=display.data_window, color=color.blue)
    ''',
}
async def main():
    rows = bars(160, 4)
    with TemporaryDirectory(prefix="talyx-offset-golden-") as temp:
        root = Path(temp)
        engine = PineEngine(root / "logs")
        engine.set_series("s", SYMINFO, columns(rows), None)
        try:
            collectors = {}
            for name, code in SCRIPTS.items():
                source = project(root / name, {"main.py": code})
                collector = collectors[name] = Collector()
                await engine.attach("s", source, {}, collector)
            await asyncio.gather(*(c.wait(1) for c in collectors.values()))
            items=[]
            for name, collector in collectors.items():
                item=collector.items[0]
                assert item["op"]=="replace", item
                keys=("op","time","values","colors","meta","behindChart","noScale")
                items.append({"type":"indicator","instanceId":name,"replay":False,
                              **{k:item[k] for k in keys if k in item}})
            metas={m["id"]:m for item in items for m in item["meta"]}
            assert metas["Dynamic Candles"]["kind"]=="candle" and metas["Dynamic Candles"]["dynamic"], metas
            assert metas["Wick Only"]["color"]=="na" and metas["Wick Only"]["bordercolor"]=="na", metas
            assert metas["Dynamic Bars"]["kind"]=="bar" and metas["Dynamic Bars"]["dynamic"], metas
            assert metas["Forced Candles"]["force_overlay"], metas
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"ohlc-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.},{"id":"candles","height":1.5},{"id":"bars","height":1.5}],
                "indicators":[{"id":name,"paneId":name,"visible":True} for name in SCRIPTS]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

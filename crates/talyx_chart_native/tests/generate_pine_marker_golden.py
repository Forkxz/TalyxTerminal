"""Produce the original patched Talyx worker's point marker and step/window output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_marker_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_marker_golden.ndjson"
SCRIPTS = {
    "points": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Points", overlay=False)
        def main():
            v = bar_index % 15 + 1. if bar_index % 7 != 3 else na
            plot(v, "Circles", color=na if bar_index % 6 == 2 else (color.red if bar_index % 2 else color.green), style=plot.style_circles, linewidth=3, offset=-2, show_last=48, trackprice=True)
            plot(v+19., "Cross", color=color.blue, style=plot.style_cross, linewidth=2, offset=3, show_last=40)
            plot(v+35., "Hidden Points", color=color.orange, style=plot.style_circles, linewidth=0, show_last=36)
    ''',
    "steps": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, format, na, plot, script
        @script.indicator("Step Markers", overlay=False)
        def main():
            v = bar_index % 11 + 1. if bar_index % 9 != 5 else na
            plot(v, "Step Diamonds", color=na if bar_index % 8 == 1 else (color.teal if bar_index % 2 else color.purple), style=plot.style_stepline_diamond, linewidth=2, show_last=55, format=format.percent, precision=1, trackprice=True)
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
            metas={m["id"]:m for item in items for m in item["meta"] if m["kind"]=="plot"}
            assert metas["Circles"]["style"]=="circles" and metas["Circles"]["linewidth"]==3, metas
            assert metas["Cross"]["style"]=="cross" and metas["Cross"]["offset"]==3, metas
            assert metas["Hidden Points"]["linewidth"]==0 and metas["Step Diamonds"]["style"]=="stepline_diamond", metas
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"marker-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.}, *[{"id":name,"height":1.} for name in SCRIPTS]],
                "indicators":[{"id":name,"paneId":name,"visible":True} for name in SCRIPTS]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

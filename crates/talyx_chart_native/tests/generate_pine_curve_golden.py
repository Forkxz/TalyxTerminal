"""Produce the original patched Talyx worker's curve-family output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_curve_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_curve_golden.ndjson"
SCRIPTS = {
    "lines": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Curves", overlay=False)
        def main():
            v = (bar_index % 20) - 10 if bar_index % 11 < 6 else na
            plot(v, "Continuous Line", color=color.rgb(99, 172, 255))
            plot(v+4, "Broken Line", color=color.red if bar_index % 7 < 4 else color.green, style=plot.style_linebr)
    ''',
    "steps": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Steps", overlay=False)
        def main():
            v = (bar_index % 18) - 9 if bar_index % 9 < 5 else na
            plot(v, "Continuous Step", color=color.rgb(232, 164, 80), style=plot.style_stepline)
            plot(v+4, "Broken Step", color=color.rgb(157, 118, 253) if bar_index % 13 else na, style=plot.style_steplinebr)
    ''',
    "areas": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Area", overlay=False)
        def main():
            v = (bar_index % 24) - 12 if bar_index % 10 < 7 else na
            plot(v, "Dynamic Area", color=color.new(color.blue,45) if v>0 else color.new(color.red,45), style=plot.style_area)
    ''',
    "broken-area": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Broken Area", overlay=False)
        def main():
            v = (bar_index % 24) - 12 if bar_index % 10 < 7 else na
            plot(v, "Broken Area", color=color.new(color.green,65) if v>0 else color.new(color.red,65), style=plot.style_areabr, histbase=2.0)
            plot(2.0, "Base Reference", color=color.gray)
    ''',
}

async def main():
    rows = bars(160, 4)
    with TemporaryDirectory(prefix="talyx-curve-golden-") as temp:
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
            styles={m["style"] for item in items for m in item["meta"] if m["kind"]=="plot"}
            assert styles=={"line","linebr","stepline","steplinebr","area","areabr"},styles
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"curve-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.}, *[{"id":name,"height":1.} for name in SCRIPTS]],
                "indicators":[{"id":name,"paneId":name,"visible":True} for name in SCRIPTS]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker curve styles:",sorted(styles))
        finally:
            await engine.close()
asyncio.run(main())

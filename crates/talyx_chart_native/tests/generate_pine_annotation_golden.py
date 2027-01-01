"""Produce the original patched Talyx worker's shape, char and arrow annotation output with synthetic prices.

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

DEST = Path(__file__).parent / "fixtures" / "pine_annotation_golden.ndjson"
SCRIPTS = {
    "signals": '''
        """@pyne"""
        from pynecore.lib import bar_index, close, color, display, location, na, plotarrow, plotchar, plotshape, script, shape, size
        @script.indicator("Signals", overlay=True)
        def main():
            plotshape(1. if bar_index % 7 == 0 else (na if bar_index % 7 == 1 else 0.), "Buy", style=shape.triangleup, location=location.bottom, color=na if bar_index % 14 == 0 else color.green, size=size.large, text="BUY", textcolor=color.white, offset=-2, show_last=42)
            plotchar(bar_index % 13 == 0 or bar_index % 20 == 19, "Letter", char="R", location=location.top, color=color.orange, size=size.small, text="REV", offset=2, show_last=50)
            plotarrow(3. if bar_index % 11 == 0 else (-4. if bar_index % 11 == 5 else 0.), "Direction", colorup=color.teal if bar_index % 22 else na, colordown=color.red if bar_index % 22 > 10 else na, show_last=60)
            plotshape(close+1. if bar_index % 17 == 0 else na, "Absolute", style=shape.diamond, location=location.absolute, color=color.purple, size=size.huge, show_last=60)
            plotshape(True, "Data only", display=display.data_window, color=color.blue)
    ''',
    "local": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, location, plot, plotshape, script, shape, size
        @script.indicator("Local Signals", overlay=False)
        def main():
            plot(bar_index % 9 + 1., "Anchor", style=plot.style_histogram, color=color.blue)
            plotshape(bar_index % 11 == 0, "Local", style=shape.flag, location=location.abovebar, color=color.orange, size=size.small, show_last=44)
            plotshape(bar_index % 13 == 0, "Forced", style=shape.circle, location=location.belowbar, color=color.fuchsia, size=size.tiny, offset=1, show_last=55, force_overlay=True)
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
            assert metas["Buy"]["kind"]=="shape" and metas["Buy"]["location"]=="bottom", metas
            assert metas["Letter"]["kind"]=="char" and metas["Letter"]["offset"]==2, metas
            assert metas["Direction"]["kind"]=="arrow" and metas["Direction"]["dynamic"], metas
            assert metas["Absolute"]["location"]=="absolute" and metas["Forced"]["force_overlay"], metas
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"annotation-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":3.}, {"id":"local","height":1.}],
                "indicators":[{"id":"signals","paneId":"price","visible":True}, {"id":"local","paneId":"local","visible":True}]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

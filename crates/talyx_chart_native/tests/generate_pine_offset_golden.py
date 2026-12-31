"""Produce the original patched Talyx worker's offset/window/format output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_offset_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_offset_golden.ndjson"
SCRIPTS = {
    "offset": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, na, plot, script
        @script.indicator("Offset", overlay=False)
        def main():
            v = bar_index % 17 + 0.25 if bar_index % 8 != 3 else na
            plot(v, "Past Window", color=color.red if bar_index % 2 else color.green, offset=-3, show_last=24, trackprice=True)
            plot(v+4, "Future Window", color=color.blue, offset=4, show_last=24, trackprice=True, style=plot.style_linebr)
    ''',
    "percent": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, format, plot, script
        @script.indicator("Percent", overlay=False)
        def main():
            plot((bar_index % 20) * 0.25, "Percent", color=color.rgb(99,172,255), format=format.percent, precision=1, show_last=36, trackprice=True)
    ''',
    "amount": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, format, plot, script
        @script.indicator("Volume", overlay=False)
        def main():
            plot((bar_index % 21 - 10) * 1000., "Volume Curve", color=color.rgb(232,164,80), format=format.volume, show_last=35)
    ''',
    "columns": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, format, plot, script
        @script.indicator("Volume Columns", overlay=False)
        def main():
            plot((bar_index % 17 + 1) * 1000., "Volume Columns", color=color.green if bar_index % 2 else color.red, format=format.volume, style=plot.style_columns, offset=-2, show_last=30, trackprice=True)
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
            assert metas["Past Window"]["offset"]==-3 and metas["Future Window"]["offset"]==4,metas
            assert metas["Past Window"]["show_last"]==24 and metas["Past Window"]["trackprice"] is True,metas
            assert metas["Percent"]["format"]=="percent" and metas["Volume Columns"]["format"]=="volume",metas
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"offset-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.}, *[{"id":name,"height":1.} for name in SCRIPTS]],
                "indicators":[{"id":name,"paneId":name,"visible":True} for name in SCRIPTS]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

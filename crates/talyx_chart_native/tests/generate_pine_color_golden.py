"""Produce the original patched Talyx worker's background and price-bar color output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_color_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_color_golden.ndjson"
SCRIPTS = {
    "base": '''
        """@pyne"""
        from pynecore.lib import bar_index, bgcolor, barcolor, color, na, script
        @script.indicator("Base colors", overlay=True)
        def main():
            bgcolor(color.new(color.blue, 78) if bar_index % 12 < 5 else na, title="Base BG")
            bgcolor(color.new(color.orange, 70) if bar_index % 12 == 2 else na, offset=1, show_last=3, title="Later BG")
            barcolor(color.yellow if bar_index % 6 < 2 else na, title="Base bars")
            barcolor(color.fuchsia if bar_index % 9 == 3 else na, offset=-1, title="Later bars")
    ''',
    "local": '''
        """@pyne"""
        from pynecore.lib import bar_index, bgcolor, barcolor, color, na, script
        @script.indicator("Local colors", overlay=False)
        def main():
            bgcolor(color.new(color.teal, 68) if bar_index % 8 < 3 else na, title="Local BG")
            bgcolor(color.new(color.purple, 65) if bar_index % 10 < 2 else na, offset=-2, force_overlay=True, title="Forced BG")
            barcolor(color.aqua if bar_index % 5 == 2 else na, offset=1, title="Local bars")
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
            metas={name:{m["title"]:m for m in item["meta"]} for name,item in zip(SCRIPTS,items)}
            assert metas["base"]["Later BG"]["kind"]=="bgcolor" and metas["base"]["Later BG"]["offset"]==1
            assert metas["local"]["Forced BG"]["force_overlay"] and metas["local"]["Local bars"]["offset"]==1
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"colors-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":3.},{"id":"local","height":1.}],
                "indicators":[{"id":"base","paneId":"price","visible":True},{"id":"local","paneId":"local","visible":True}]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

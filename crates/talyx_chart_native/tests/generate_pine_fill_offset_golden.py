"""Produce the original patched Talyx worker's shifted fill/window output with synthetic prices.

Run from the repository root with the 6.10.7-8talyx PyneCore dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_fill_offset_golden.py
On Linux use the bundled hash-verified patched wheel's pure-Python files only.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_fill_offset_golden.ndjson"
SCRIPTS = {
    "same": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, fill, na, plot, script
        @script.indicator("Same Offset", overlay=False)
        def main():
            a = plot(bar_index % 11 + 10. if bar_index % 9 != 2 else na, "Same A", offset=3, show_last=10)
            b = plot(bar_index % 11 + 1., "Same B", offset=3, show_last=10)
            fill(a, b, color=color.new(color.green if bar_index % 2 else color.red, 50) if bar_index % 7 != 1 else na, title="Same", show_last=30, fillgaps=False)
    ''',
    "mixed": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, fill, na, plot, script
        @script.indicator("Different Offsets", overlay=False)
        def main():
            a = plot(bar_index % 11 + 16., "Mixed A", offset=-4)
            b = plot(bar_index % 13 + 1. if bar_index % 7 != 2 else na, "Mixed B", offset=2)
            fill(a, b, color=color.new(color.blue if bar_index % 2 else color.orange, 55) if bar_index % 8 != 3 else na, title="Mixed", show_last=33, fillgaps=True)
    ''',
    "past": '''
        """@pyne"""
        from pynecore.lib import bar_index, color, fill, plot, script
        @script.indicator("Past Gradient", overlay=False)
        def main():
            a = plot(bar_index % 15 + 15., "Past A", offset=-2, show_last=35)
            b = plot(bar_index % 15 + 1., "Past B", offset=-2, show_last=35)
            fill(a, b, 30., 0., color.new(color.teal if bar_index % 2 else color.purple, 65), color.new(color.gray, 80), title="Gradient")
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
            metas={m["title"]:m for item in items for m in item["meta"] if m["kind"]=="fill"}
            assert metas["Same"]["show_last"]==30 and metas["Mixed"]["show_last"]==33,metas
            assert all(m["dynamic"] for m in metas.values()), metas
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"fill-offset-golden-chart","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.}, *[{"id":name,"height":1.} for name in SCRIPTS]],
                "indicators":[{"id":name,"paneId":name,"visible":True} for name in SCRIPTS]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Original patched worker metadata:",json.dumps(metas))
        finally:
            await engine.close()
asyncio.run(main())

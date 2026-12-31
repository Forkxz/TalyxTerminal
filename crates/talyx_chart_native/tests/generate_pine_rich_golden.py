"""Generate an NDJSON golden from the original actual Pynesys/PyneCore worker.

Run with repo Python deps (including the repo-patched 6.10.7-8talyx PyneCore), from repo root:
  PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/generate_pine_rich_golden.py
Only deterministic synthetic prices and temporary projects/worker logs are used.
Linux CI may use the pure-Python files from the hash-verified bundled 8talyx wheel
without foreign native binaries; do not substitute the unpatched public PyneCore.
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory

from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, builtin, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_rich_golden.ndjson"
async def main():
    rows = bars(160, 4)
    with TemporaryDirectory(prefix="talyx-pine-golden-") as temp:
        root = Path(temp)
        engine = PineEngine(root / "logs")
        engine.set_series("s", SYMINFO, columns(rows), None)
        source = project(root / "bands", {"main.py": '''
            """@pyne"""
            from pynecore.lib import bar_index, close, color, fill, hline, na, plot, script
            @script.indicator("Test Band", overlay=False)
            def main():
                left = plot(close if bar_index % 7 else na, "left")
                right = plot(close + (1 if bar_index % 2 else -1), "right")
                fill(left, right, color=color.new(color.blue, 70) if bar_index % 3 else na, fillgaps=False)
                hline(100., "Reference", color=color.red, linestyle=hline.style_dotted)
        '''})
        rsi, band = Collector(), Collector()
        try:
            await engine.attach("s", builtin("rsi"), {}, rsi)
            await engine.attach("s", source, {}, band)
            await asyncio.gather(rsi.wait(1), band.wait(1))
            items = []
            for name, collector in [("builtin-rsi", rsi), ("custom-band", band)]:
                item = collector.items[0]
                assert item["op"] == "replace", item
                assert any(m["kind"] == "hline" for m in item["meta"]), item["meta"]
                assert any(m["kind"] == "fill" for m in item["meta"]), item["meta"]
                keys = ("op","time","values","colors","meta","behindChart","noScale")
                items.append({"type":"indicator","instanceId":name,"replay":False,
                              **{k:item[k] for k in keys if k in item}})
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"golden-chart","instrument":BTC,"series":series_of(BTC,"1m"),
                "chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":3.},{"id":"rsi","height":1.},{"id":"bands","height":1.}],
                "indicators":[{"id":"builtin-rsi","paneId":"rsi","visible":True},{"id":"custom-band","paneId":"bands","visible":True}]}}
            # Mark the fixture symbol synthetic even though the original test fake instrument schema is reused.
            doc["document"]["instrument"]={**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"}
            price={"type":"bars","op":"replace","replay":False,**columns(rows)}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,*items]))
            print("Actual PyneCore worker emitted", [(x["instanceId"],[(m["id"],m["kind"]) for m in x["meta"]]) for x in items])
        finally:
            await engine.close()
asyncio.run(main())

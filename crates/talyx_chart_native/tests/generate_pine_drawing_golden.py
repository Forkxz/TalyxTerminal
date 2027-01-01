"""Original patched Talyx Pyne worker's read-only line/box snapshot and delta.
Run with the repo's 6.10.7-8talyx worker (Linux pure-Python wheel files).
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_drawing_golden.ndjson"
SOURCE = '''
    """@pyne"""
    from pynecore.lib import bar_index, barstate, box, close, color, extend, line, plot, script, time, xloc
    from pynecore.types import Persistent
    @script.indicator("Script drawing objects", overlay=False)
    def main():
        moving: Persistent[line] = None
        region: Persistent[box] = None
        plot(close-100., "Local host", style=plot.style_histogram, color=color.blue)
        if bar_index == 130:
            line.new(bar_index-22, close-100., bar_index-3, close-98., color=color.yellow, width=2, style=line.style_dashed)
            box.new(bar_index-14, close-97., bar_index-5, close-100., border_color=color.teal, border_width=2, bgcolor=color.new(color.teal,75))
        if bar_index == 145:
            line.new(time-12*60000, close-2., time-30000, close+2., xloc=xloc.bar_time, color=color.orange, style=line.style_arrow_right, width=2, force_overlay=True)
            line.new(bar_index-8, close+1., bar_index-3, close+1., extend=extend.right, color=color.purple, style=line.style_dotted, force_overlay=True)
        if barstate.islast:
            if moving is not None:
                line.delete(moving)
            moving=line.new(bar_index-2,close-100.,bar_index-2,close-97.,extend=extend.both,color=color.fuchsia,width=2)
            if region is None:
                region=box.new(bar_index-18,close+1.,bar_index-3,close-1.5,bgcolor=color.new(color.green,78),border_color=color.green,border_style=line.style_dotted,border_width=2,force_overlay=True)
            else:
                box.set_right(region,bar_index-2)
'''
async def main():
    rows=bars(161,4)
    with TemporaryDirectory(prefix="talyx-pine-drawing-golden-") as temp:
        root=Path(temp)
        engine=PineEngine(root/"logs")
        engine.set_series("s",SYMINFO,columns(rows[:160]),None)
        try:
            collector=Collector()
            await engine.attach("s",project(root/"drawing",{"main.py":SOURCE}),{},collector)
            await collector.wait(1)
            first=collector.items[0]
            assert first["op"]=="replace" and len(first["drawings"]["lines"])==4 and len(first["drawings"]["boxes"])==2, first.keys()
            engine.bar("s",rows[160],True)
            await collector.wait_until(lambda items:any(it.get("drawingChanges") for it in items[1:]))
            second=next(it for it in collector.items[1:] if it.get("drawingChanges"))
            assert second["op"] in ("append","update") and "lines" in second["drawingChanges"] and "boxes" in second["drawingChanges"], second
            keys=("op","time","values","colors","meta","behindChart","noScale","drawings","drawingChanges","barIndexOffset")
            item=lambda i:{"type":"indicator","instanceId":"drawing","replay":False,**{k:i[k] for k in keys if k in i}}
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"pine-drawing-golden","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
                "series":series_of(BTC,"1m"),"chartType":"candles","projection":{},"drawings":{},"display":{},
                "panes":[{"id":"price","height":2.},{"id":"local","height":1.}],
                "indicators":[{"id":"drawing","paneId":"local","visible":True}]}}
            price={"type":"bars","op":"replace","replay":False,**columns(rows[:160])}
            next_price={"type":"bars","op":"append","replay":False,**columns(rows[160:])}
            DEST.write_text("".join(json.dumps(x,allow_nan=False,separators=(",",":"))+"\n" for x in [doc,price,item(first),next_price,item(second)]))
            print("Original worker snapshot:",json.dumps(first["drawings"]))
            print("Original worker delta:",json.dumps(second["drawingChanges"]))
        finally:
            await engine.close()
asyncio.run(main())

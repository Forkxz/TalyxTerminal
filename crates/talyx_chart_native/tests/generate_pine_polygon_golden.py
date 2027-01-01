"""Original patched Talyx Pyne worker's read-only linefill/polyline snapshot and delta.
Run with the repo's 6.10.7-8talyx worker (Linux pure-Python wheel files).
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_polygon_golden.ndjson"
SOURCE = '''
    """@pyne"""
    from pynecore.lib import bar_index, barstate, chart, close, color, extend, line, linefill, plot, polyline, script, time, xloc
    from pynecore.types import Persistent
    @script.indicator("Script polygons", overlay=False)
    def main():
        moving: Persistent[polyline] = None
        region: Persistent[linefill] = None
        upper: Persistent[line] = None
        plot(close-100., "Local host", style=plot.style_histogram, color=color.blue)
        if bar_index == 145:
            a = line.new(bar_index-26,close-3.,bar_index-5,close+3.,color=color.orange,force_overlay=True)
            b = line.new(bar_index-26,close+3.,bar_index-5,close-3.,color=color.teal,force_overlay=True)
            linefill.new(a,b,color.new(color.orange,65))
            upper = line.new(bar_index-20,close-98.,bar_index-6,close-97.,color=color.yellow,extend=extend.right)
            lower = line.new(bar_index-20,close-101.,bar_index-6,close-100.,color=color.teal,extend=extend.right)
            region = linefill.new(upper,lower,color.new(color.teal,72))
            polyline.new([chart.point.from_index(bar_index-23,close-2.),
                          chart.point.from_index(bar_index-17,close+1.),
                          chart.point.from_index(bar_index-10,close-1.),
                          chart.point.from_index(bar_index-5,close+2.)],
                         closed=False, line_color=color.fuchsia, fill_color=color.new(color.fuchsia,80),
                         line_style=polyline.style_dashed,line_width=2,force_overlay=True)
        if barstate.islast:
            if moving is not None:
                polyline.delete(moving)
            moving=polyline.new([chart.point.from_time(time-16*60000,close-101.),
                                 chart.point.from_time(time-12*60000,close-96.),
                                 chart.point.from_time(time-8*60000,close-99.),
                                 chart.point.from_time(time-4*60000,close-96.),
                                 chart.point.from_time(time-30000,close-101.)],
                                xloc=xloc.bar_time,closed=True,line_color=color.lime,fill_color=color.new(color.lime,83),
                                line_style=polyline.style_dotted,line_width=2)
            if upper is not None:
                line.set_y2(upper,close-97.)
            if region is not None:
                linefill.set_color(region,color.new(color.teal,70))
'''
async def main():
    rows=bars(161,4)
    with TemporaryDirectory(prefix="talyx-pine-polygon-golden-") as temp:
        root=Path(temp)
        engine=PineEngine(root/"logs")
        engine.set_series("s",SYMINFO,columns(rows[:160]),None)
        try:
            collector=Collector()
            await engine.attach("s",project(root/"drawing",{"main.py":SOURCE}),{},collector)
            await collector.wait(1)
            first=collector.items[0]
            assert first["op"]=="replace" and len(first["drawings"]["linefills"])==2 and len(first["drawings"]["polylines"])==2, first.keys()
            engine.bar("s",rows[160],True)
            await collector.wait_until(lambda items:any(it.get("drawingChanges") for it in items[1:]))
            second=next(it for it in collector.items[1:] if it.get("drawingChanges"))
            assert second["op"] in ("append","update") and "linefills" in second["drawingChanges"] and "polylines" in second["drawingChanges"], second
            keys=("op","time","values","colors","meta","behindChart","noScale","drawings","drawingChanges","barIndexOffset")
            item=lambda i:{"type":"indicator","instanceId":"drawing","replay":False,**{k:i[k] for k in keys if k in i}}
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"pine-polygon-golden","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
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

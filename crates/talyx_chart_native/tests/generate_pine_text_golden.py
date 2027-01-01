"""Original patched Talyx Pyne worker's read-only label/table snapshot and delta.
Run with the repo's 6.10.7-8talyx worker (Linux pure-Python wheel files).
"""
import asyncio
import json
from pathlib import Path
from tempfile import TemporaryDirectory
from modules.chart.backend.pine.engine import PineEngine
from tests.unit.chart.test_pine_engine import SYMINFO, Collector, bars, columns, project
from tests.unit.chart.fake_market import BTC, series_of

DEST = Path(__file__).parent / "fixtures" / "pine_text_golden.ndjson"
SOURCE = '''
    """@pyne"""
    from pynecore.lib import bar_index, barstate, close, color, label, plot, position, script, size, table, text, time, xloc, yloc
    from pynecore.types import Persistent
    @script.indicator("Script text objects", overlay=False)
    def main():
        moving: Persistent[label] = None
        panel: Persistent[table] = None
        plot(close-100., "Local host", style=plot.style_histogram, color=color.blue)
        if bar_index == 145:
            label.new(bar_index-18,close+1.,"Price\\nleft",style=label.style_label_left,color=color.orange,textalign=text.align_left,size=size.small,tooltip="Price label",force_overlay=True)
            label.new(time-7*60000-30000,0.,"Above actual bar",xloc=xloc.bar_time,yloc=yloc.abovebar,color=color.teal,style=label.style_label_down,force_overlay=True,tooltip="Actual candle high")
            label.new(bar_index-7,0.,"Local below",yloc=yloc.belowbar,color=color.purple,style=label.style_label_up,tooltip="Local numeric value")
            panel=table.new(position.top_right,2,3,bgcolor=color.new(color.gray,50),frame_color=color.aqua,frame_width=2,border_color=color.gray,border_width=1,force_overlay=True)
            table.cell(panel,0,0,"Merged header",bgcolor=color.new(color.teal,25),text_color=color.white,text_size=size.large)
            table.cell(panel,1,0,"Covered")
            table.merge_cells(panel,0,0,1,0)
            table.cell(panel,0,1,"Price",text_halign=text.align_left,text_color=color.white)
            table.cell(panel,1,1,"1",text_halign=text.align_right,text_color=color.yellow,text_size=14)
            table.cell(panel,0,2,"Two\\nlines",text_valign=text.align_top,text_color=color.white,bgcolor=color.new(color.blue,80))
            local_table=table.new(position.bottom_left,1,1,bgcolor=color.new(color.blue,70),frame_color=color.yellow,frame_width=1)
            table.cell(local_table,0,0,"Local table",text_color=color.white,text_size=size.small)
        if barstate.islast:
            if moving is not None:
                label.delete(moving)
            moving=label.new(time-30000,close-100.,"Local price",xloc=xloc.bar_time,style=label.style_label_right,color=color.lime,textcolor=color.black,size=size.normal)
            if panel is not None:
                table.cell_set_text(panel,1,1,str(bar_index))
'''
async def main():
    rows=bars(161,4)
    with TemporaryDirectory(prefix="talyx-pine-text-golden-") as temp:
        root=Path(temp)
        engine=PineEngine(root/"logs")
        engine.set_series("s",SYMINFO,columns(rows[:160]),None)
        try:
            collector=Collector()
            await engine.attach("s",project(root/"drawing",{"main.py":SOURCE}),{},collector)
            await collector.wait(1)
            first=collector.items[0]
            assert first["op"]=="replace" and len(first["drawings"]["labels"])==4 and len(first["drawings"]["tables"])==2, first.keys()
            engine.bar("s",rows[160],True)
            await collector.wait_until(lambda items:any(it.get("drawingChanges") for it in items[1:]))
            second=next(it for it in collector.items[1:] if it.get("drawingChanges"))
            assert second["op"] in ("append","update") and "labels" in second["drawingChanges"] and "tables" in second["drawingChanges"], second
            keys=("op","time","values","colors","meta","behindChart","noScale","drawings","drawingChanges","barIndexOffset")
            item=lambda i:{"type":"indicator","instanceId":"drawing","replay":False,**{k:i[k] for k in keys if k in i}}
            doc={"type":"document","revision":1,"drawingGroup":"golden","document":{
                "id":"pine-text-golden","instrument":{**BTC,"symbol":"SYNTHETIC","displaySymbol":"SYNTHETIC"},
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

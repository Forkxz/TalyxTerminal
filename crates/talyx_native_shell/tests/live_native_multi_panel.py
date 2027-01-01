"""Actual multi-panel Shell layout and scoped one-at-a-time Chart preview.
Original Host has one native observer lease per workspace. No new backend
lease, synthetic owner registration, chart algorithms or user data.
"""
import asyncio
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import wait_for
from live_native_chart_embed_pin import market_source

async def gui(p,ws,saved,output):
    from Xlib import X, display, protocol
    from Xlib.ext import xtest
    from PIL import Image
    binary=os.environ["TALYX_NATIVE_GUI_BINARY"]
    origin=f"http://127.0.0.1:{p.port}/"
    proc=await asyncio.create_subprocess_exec(binary,"--host",f"ws://127.0.0.1:{p.port}/ws/bridge",
        "--origin",origin,"--open-snapshot",saved["snapshotId"],env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
    conn=None
    try:
        await wait_for(lambda:ws in p.host.workspaces.native_window_owners or proc.returncode is not None)
        assert proc.returncode is None
        owner=p.host.workspaces.native_window_owners[ws]
        await wait_for(lambda:owner.sequence>=2)
        conn=display.Display(); root=conn.screen().root
        win=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        async def move(x,y):
            point=root.translate_coords(win,x,y)
            xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y);conn.sync()
            await asyncio.sleep(.12)
        async def click(x,y):
            await move(x,y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.1)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.3)
        async def drag(a,b):
            await move(*a)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.15)
            await move(*b);await asyncio.sleep(.3)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.3)
        def capture(path):
            geo=win.get_geometry();snap=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            image=Image.frombytes("RGB",(geo.width,geo.height),snap.data,"raw","BGRX")
            assert image.size==(1180,760)
            image.save(path)
        await asyncio.sleep(4)  # both actual inventory requests complete
        capture(output/"initial-inventory-debug.png")
        # First and second groups are simultaneously visible. Open each only
        # after the previous real observer has fully released at the Host.
        await click(280,320)
        await wait_for(lambda:ws in p.host.workspaces.native_chart_previews or proc.returncode is not None)
        assert proc.returncode is None
        first=p.host.workspaces.native_chart_previews[ws]
        await asyncio.sleep(2)
        await click(865,348)  # visible disabled button while first observer is active
        assert p.host.workspaces.native_chart_previews[ws] is first
        await click(120,226)  # Back to Chart inventory
        await wait_for(lambda:ws not in p.host.workspaces.native_chart_previews)
        await asyncio.sleep(1)
        await click(660,195) # focus visible right panel tab
        await click(880,320)
        await wait_for(lambda:ws in p.host.workspaces.native_chart_previews or proc.returncode is not None)
        assert proc.returncode is None
        second=p.host.workspaces.native_chart_previews[ws]
        assert second is not first and second.session!=first.session
        await asyncio.sleep(2)
        await drag((590,510),(410,510)) # widen right, local saved divider preview
        await asyncio.sleep(2)
        assert p.host.workspaces.native_chart_previews[ws] is second
        assert p.host.workspaces.native_window_owners[ws] is owner and not p.host.workspaces.sessions
        capture(output/"TalyxShell-Stage22-multi-panel-native.png")
        # Actual orange focused border/divider is now at x410, not x590.
        # Compare the real pixels, not a synthetic layout state.
        initial=Image.open(output/"initial-inventory-debug.png").convert("RGB")
        final=Image.open(output/"TalyxShell-Stage22-multi-panel-native.png").convert("RGB")
        def orange(im,x,y):
            r,g,b=im.getpixel((x,y))
            return r>180 and 55<g<165 and b<90
        assert sum(orange(final,x,520) for x in range(405,416))>=3
        assert sum(orange(initial,x,520) for x in range(405,416))==0
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        await wait_for(lambda:not p.host.workspaces.native_chart_previews and not p.host.workspaces.native_window_owners)
    finally:
        if conn:conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def main():
    output=Path(sys.argv[1]).resolve();output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="talyx-shell-multi-panel-") as temporary:
        d=Path(temporary)
        official=prepare(d/"modules",("market",))
        entry=official/"market/backend/entry.py"
        entry.write_text(market_source(entry.read_text(),ROOT,"text"))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            ws=await p.workspace("Multi-panel synthetic fixture")
            a=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m",
                "indicators":[{"name":"sma","params":{"period":20}}]}},workspace=ws)
            b=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m",
                "indicators":[{"name":"rsi","params":{"period":14}}]}},workspace=ws)
            b=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":b["chartId"],"baseRevision":b["revision"],
                "changes":[{"kind":"chart_type","chartType":"line"}]}},workspace=ws)
            charts=[a,b]
            ids=[c["chartId"] for c in charts]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":c["chartId"],"revision":c["revision"]} for c in charts]})
            panels=[]
            for i,c in enumerate(charts):
                cid=c["chartId"];name=["Trend · SMA","Momentum · RSI"][i]
                panels.append({"id":f"panel-{i}","kind":"module:chart","state":{"panelType":"chart.main",
                    "state":{"version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},
                    "revisions":{cid:c["revision"]},"opaque":{"keep":[None,name]}}}})
            state=window_state(*panels)
            for i,panel in enumerate(panels):
                state["layout"]["panels"][panel["id"]]["title"]=["Trend · SMA","Momentum · RSI"][i]
            saved=await p.host.workspaces.save({"name":"Multi-panel synthetic fixture","workspace":state},ws)
            path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            initial=rows()
            markers=d/"markers";markers.mkdir()
            base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}"
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=base+"/ws/bridge",
                TALYX_NATIVE_TEST_ORIGIN=origin,TALYX_NATIVE_TEST_SAVE_SNAPSHOT=saved["snapshotId"],
                TALYX_NATIVE_TEST_CANVAS_MARKERS=str(markers),TALYX_MULTI_CHART_A=ids[0],TALYX_MULTI_CHART_B=ids[1])
            proc=await asyncio.create_subprocess_exec("cargo","test","--offline","--locked","--manifest-path",
                str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_multi_panel_scope",
                "--","--ignored","--nocapture",env=env)
            try:
                await wait_for(lambda:(markers/"first-loaded").exists() or proc.returncode is not None)
                assert proc.returncode is None
                first=p.host.workspaces.native_chart_previews[ws]
                assert not p.host.workspaces.sessions
                (markers/"close-first").write_text("close")
                await wait_for(lambda:(markers/"first-closed").exists() and ws not in p.host.workspaces.native_chart_previews)
                (markers/"released").write_text("released")
                await wait_for(lambda:(markers/"second-loaded").exists() or proc.returncode is not None)
                assert proc.returncode is None
                second=p.host.workspaces.native_chart_previews[ws]
                assert first is not second and first.session!=second.session
                # Genuine ordinary Chart stream (before any shown registration)
                # wins immediately; native scope cannot keep stale chart geometry.
                async with websockets.connect(base+"/ws/bridge",origin=origin) as other:
                    stamp=json.loads((await other.recv()).split(b"\n")[0])
                    uri=base+f"/m/chart/streams/chart/{ids[0]}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":ws})
                    async with websockets.connect(uri) as normal:
                        await normal.recv()
                        assert await asyncio.wait_for(proc.wait(),20)==0
                await wait_for(lambda:not p.host.workspaces.chart_window_streams and not p.host.workspaces.native_chart_previews)
            finally:
                if proc.returncode is None:proc.kill();await proc.wait()
            assert rows()==initial and path.read_bytes()==before
            if "--gui" in sys.argv:
                await gui(p,ws,saved,output)
                assert rows()==initial and path.read_bytes()==before
            print("Actual isolated two distinct Chart panels, exact scope/revision, one-at-a-time observer handoff, ordinary precedence, local-only resize/selection, raw snapshot and chart rows unchanged")
if __name__=="__main__":asyncio.run(main())

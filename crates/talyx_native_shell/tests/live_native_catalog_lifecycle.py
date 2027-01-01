"""Actual native saved-workspace catalog/focus/reload/reopen.
Disposable original Host and official Chart worker; only synthetic Market.
One intentional fixture rename/close/reopen via original public Host routes.
No owner/window registration is fabricated, no user data or module writes.
"""
import asyncio
from contextlib import closing
import os
from pathlib import Path
import sqlite3
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import wait_for
from live_native_chart_embed_pin import market_source

async def gui(p,ws,saved,output):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image
    binary=os.environ["TALYX_NATIVE_GUI_BINARY"]
    origin=f"http://127.0.0.1:{p.port}/"
    proc=await asyncio.create_subprocess_exec(binary,"--host",f"ws://127.0.0.1:{p.port}/ws/bridge",
        "--origin",origin,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
    conn=None
    try:
        await asyncio.sleep(3)
        assert proc.returncode is None
        conn=display.Display();root=conn.screen().root
        win=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        async def click(x,y):
            point=root.translate_coords(win,x,y)
            xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.1)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.5)
        def snap(name):
            geo=win.get_geometry();pixels=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            im=Image.frombytes("RGB",(geo.width,geo.height),pixels.data,"raw","BGRX")
            assert im.size==(1180,760);im.save(output/name)
        async def owner():
            await wait_for(lambda:ws in p.host.workspaces.native_window_owners or proc.returncode is not None)
            assert proc.returncode is None and not p.host.workspaces.sessions
            return p.host.workspaces.native_window_owners[ws]
        # Original native Home -> Workspaces catalog -> explicit open saved.
        await click(154,15)
        await asyncio.sleep(1)
        snap("initial-manager-debug.png")
        await click(1080,174)
        first_owner=await owner()
        assert p.host.workspaces.is_open(ws)
        # Current snapshot stays mounted over two actual background catalog polls:
        # the verified preview must not be disposed just because Refresh ran.
        await click(120,245);await asyncio.sleep(2)
        await click(266,304)
        await wait_for(lambda:ws in p.host.workspaces.native_chart_previews)
        first_preview=p.host.workspaces.native_chart_previews[ws]
        await asyncio.sleep(7)
        assert p.host.workspaces.native_chart_previews[ws] is first_preview
        assert p.host.workspaces.native_window_owners[ws] is first_owner
        # Genuine public Host rename revokes old preview; automatic catalog
        # refresh hides stale panels and requires an explicit reload.
        renamed=await p.call("platform.workspace.rename",{"snapshotId":saved["snapshotId"],
            "expectedRevision":saved["revision"],"name":"Renamed on Host · fixture"})
        assert renamed["revision"]!=saved["revision"]
        await wait_for(lambda:ws not in p.host.workspaces.native_chart_previews and ws not in p.host.workspaces.native_window_owners)
        await asyncio.sleep(4)
        snap("TalyxShell-Stage23-stale-preview-native.png")
        assert ws not in p.host.workspaces.native_chart_previews and ws not in p.host.workspaces.native_window_owners
        await click(90,258) # Reload saved preview
        second_owner=await owner()
        assert second_owner is not first_owner
        fresh=await p.host.workspaces.load(saved["snapshotId"])
        assert fresh["revision"]==renamed["revision"]
        # Genuine Host close retains saved workspace; stale local tab must not
        # automatically resurrect it. User clicks explicit Reopen.
        await p.call("platform.workspace.close",{"workspaceId":ws})
        await wait_for(lambda:not p.host.workspaces.is_open(ws) and ws not in p.host.workspaces.native_window_owners)
        await asyncio.sleep(4)
        assert not p.host.workspaces.is_open(ws)
        snap("closed-preview-debug.png")
        await click(95,258)
        third_owner=await owner()
        assert third_owner is not second_owner and p.host.workspaces.is_open(ws)
        # Navigate back to manager, then focus the same native tab again.
        await click(154,15)
        await wait_for(lambda:ws not in p.host.workspaces.native_window_owners)
        await asyncio.sleep(3)
        snap("focus-manager-debug.png")
        await click(1080,193)
        fourth_owner=await owner()
        assert fourth_owner is not third_owner
        # Close native tab only: Host record still open, no ordinary registration.
        snap("focused-workspace-debug.png")
        await click(216,88)
        await asyncio.sleep(2)
        await wait_for(lambda:ws not in p.host.workspaces.native_window_owners)
        assert p.host.workspaces.is_open(ws) and not p.host.workspaces.sessions
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        await wait_for(lambda:not p.host.workspaces.native_window_owners and not p.host.workspaces.native_chart_previews)
        return fresh
    finally:
        if conn:conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def main():
    output=Path(sys.argv[1]).resolve();output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="talyx-native-catalog-") as directory:
        d=Path(directory);official=prepare(d/"modules",("market",))
        entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            ws=await p.workspace("Saved lifecycle fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid=chart["chartId"];revision=chart["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":revision}]})
            state=window_state({"id":"chart","kind":"module:chart","state":{"panelType":"chart.main",
                "state":{"version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},
                    "revisions":{cid:revision},"opaque":{"kept":[None,2]}}}})
            saved=await p.host.workspaces.save({"name":"Saved lifecycle fixture","workspace":state},ws)
            snapshot_path=p.host.workspaces._snapshot_path(saved["snapshotId"])
            before=snapshot_path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            original=rows()
            await p.call("platform.workspace.close",{"workspaceId":ws})
            assert not p.host.workspaces.is_open(ws)
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=f"ws://127.0.0.1:{p.port}/ws/bridge",
                TALYX_NATIVE_TEST_ORIGIN=f"http://127.0.0.1:{p.port}",TALYX_NATIVE_TEST_SAVE_SNAPSHOT=saved["snapshotId"])
            proc=await asyncio.create_subprocess_exec("cargo","test","--offline","--locked","--manifest-path",
                str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_catalog_open",
                "--","--ignored","--nocapture",env=env)
            try:assert await asyncio.wait_for(proc.wait(),25)==0
            finally:
                if proc.returncode is None:proc.kill();await proc.wait()
            assert p.host.workspaces.is_open(ws) and snapshot_path.read_bytes()==before and rows()==original
            await p.call("platform.workspace.close",{"workspaceId":ws})
            assert not p.host.workspaces.is_open(ws)
            if "--gui" in sys.argv:
                fresh=await gui(p,ws,saved,output)
                assert fresh["workspace"]==state and rows()==original
                assert await p.host.workspaces.load(saved["snapshotId"])==fresh
                assert snapshot_path.read_bytes()!=before # only intentional fixture rename
            print("Verified actual Host catalog stale-revision rejection, explicit open/reopen/focus/local close, unchanged active observer across polls, old preview hidden after rename/close; exact unchanged Chart rows and opaque snapshot state")
if __name__=="__main__":asyncio.run(main())

"""Actual read-only mounted module scope: one real claim, per-mount epoch and release.
Original isolated Host/official Chart + synthetic fixture Market. No writes from native UI.
"""
from __future__ import annotations
import asyncio
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode
import httpx
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_embed_pin import market_source
from live_native_chart_module import bridge
from live_native_module_attention import words,until
from talyx_sdk.native_save_fence import admission_state,CHART_DATABASE
from talyx_sdk.native_module import NativeOperationFence
from PIL import Image
from Xlib import X,display,protocol
from Xlib.ext import xtest

PIN="567ff9b87c5607541334c940628984ab820ea374"

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_MOUNTED_SCOPE")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    conn=display.Display();root=conn.screen().root;proc=None;operations=[]
    try:
        with tempfile.TemporaryDirectory(prefix="talyx-participant-inventory-") as folder:
            d=Path(folder);official=prepare(d/"modules",("market",))
            entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
            (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
            async with running(d,official_root=official,wait=("market","chart")) as p:
                host=p.host
                async def fixture(name,mode):
                    ws=await p.workspace(name);charts=[]
                    for _ in range(2 if mode=="valid" else 1):
                        ch=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                        charts.append({"chartId":ch["chartId"],"revision":ch["revision"]})
                    await route(p,"chart","POST","/charts/save",ws,{"charts":charts})
                    def panel(id,ch):
                        return {"id":id,"kind":"module:chart","state":{"panelType":"chart.main","state":{"version":1,
                            "layout":{"charts":[ch["chartId"]],"active":ch["chartId"]},"revisions":{ch["chartId"]:ch["revision"]},
                            "opaque":[None,{"keep":id}]}}}
                    panels=[panel("chart-a",charts[0])]
                    if mode=="valid":panels.append(panel("chart-b",charts[1]))
                    elif mode=="duplicate":panels.append(panel("chart-b",charts[0]))
                    else:panels.append({"id":"market-b","kind":"module:market","state":{"panelType":"market.main","state":{"opaque":"unmounted market"}}})
                    saved=await host.workspaces.save({"name":name,"workspace":window_state(*panels)},ws)
                    return ws,saved,sorted(charts,key=lambda ch:ch["chartId"])
                valid=await fixture("Two saved Charts","valid")
                def image(scope):
                    ws,saved,_=scope
                    with closing(sqlite3.connect((d/"data"/CHART_DATABASE).as_uri()+"?mode=ro",uri=True)) as db:
                        db.execute("PRAGMA query_only=ON")
                        rows=db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
                    return host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes(),rows
                before=image(valid)
                # Trace actual Host fence application; no route secret/session
                # or document data. Host still verifies real worker receipt.
                apply=NativeOperationFence.apply
                def traced(fence,op):
                    actual=apply(fence,op)
                    operations.append({k:actual[k] for k in
                        ("generation","sequence","op","action","chartRevision","writeAuthorized")})
                    return actual
                NativeOperationFence.apply=traced
                try:
                    base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}/"
                    async def launch(scope):
                        ws,saved,_=scope
                        process=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_GUI_BINARY"],"--host",base+"/ws/bridge",
                            "--origin",origin,"--open-snapshot",saved["snapshotId"],env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                        win=await until(lambda:next((w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or "") and
                                    w.get_attributes().map_state==X.IsViewable),None))
                        win.set_input_focus(X.RevertToParent,X.CurrentTime)
                        owner=await until(lambda:host.workspaces.native_window_owners.get(ws))
                        await until(lambda:owner.sequence>=2)
                        return process,win,owner
                    def capture():
                        geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
                        im=Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
                        assert im.size==(1180,760);return im
                    async def has(label,box=(0,0,1180,760)):
                        try:
                            async with asyncio.timeout(30):
                                while True:
                                    rows=await asyncio.to_thread(words,capture(),box)
                                    match=next((r for r in rows if r["text"].lower()==label.lower()),None)
                                    if match:return match
                                    await asyncio.sleep(.2)
                        except TimeoutError:
                            capture().save(output/"locator-failure.png")
                            raise AssertionError((label,words(capture(),box),operations))
                    async def click(label,box=(0,0,1180,760)):
                        r=await has(label,box);pt=root.translate_coords(win,round(r["x"]+r["w"]/2),round(r["y"]+r["h"]/2))
                        xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y);xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                        await asyncio.sleep(.08);xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.4)
                    async def close():
                        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
                        win.send_event(event,event_mask=0);conn.sync()
                        assert await asyncio.wait_for(proc.wait(),15)==0
                        await until(lambda:not host.workspaces.native_window_owners and not host.workspaces.native_chart_module_owners and not host.workspaces.native_chart_previews)
                    async def review():
                        await click("Review",(0,100,1180,155))
                        await has("blocked",(0,145,1100,450))
                    known=set()
                    async def verify_inventory():
                        await review()
                        await click("Confirm",(0,145,1000,550))
                        await has("verified:",(0,145,1100,550))
                    async def mount(index,serial,epoch):
                        # The two "Inspect scope" rows are separate physical buttons.
                        rows=[r for r in await asyncio.to_thread(words,capture(),(0,145,1180,620))
                              if r["text"].lower()=="inspect"]
                        assert len(rows)==2,rows
                        row=sorted(rows,key=lambda r:r["y"])[index]
                        point=root.translate_coords(win,round(row["x"]+row["w"]/2),round(row["y"]+row["h"]/2))
                        xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
                        xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                        await asyncio.sleep(.08);xtest.fake_input(conn,X.ButtonRelease,1);conn.sync()
                        ws=valid[0]
                        claim=await until(lambda:host.workspaces.native_chart_module_owners.get(ws))
                        assert claim.presentation is owner and claim.chart_id==valid[2][index]["chartId"]
                        await has("epoch",(0,145,1180,740))
                        await until(lambda:operations and operations[-1]["generation"] not in known and operations[-1]["sequence"]>=4)
                        gen=operations[-1]["generation"];known.add(gen)
                        group=[o for o in operations if o["generation"]==gen]
                        assert [o["op"] for o in group[:4]]==["prepare","commit","prepare","cancel"],group
                        assert all(not o["writeAuthorized"] and o["action"]=="read_chart" for o in group)
                        assert host.workspaces.native_chart_module_owners[ws] is claim
                        assert not host.workspaces.native_writer_reservations and not host.workspaces.native_chart_previews
                        await asyncio.sleep(.8)
                        tokens=words(capture(),(0,145,1180,740))
                        ep=next(r for r in tokens if r["text"].lower()=="epoch")
                        assert any(r["text"]==str(epoch) and abs(r["y"]-ep["y"])<12 and r["x"]>ep["x"] for r in tokens),tokens
                        capture().save(output/f"TalyxShell-Stage36-mounted-{serial}.png")
                        return claim,gen
                    async def release(claim):
                        await click("Release",(0,145,1180,740))
                        await until(lambda:claim.revoked.is_set() and not host.workspaces.native_chart_module_owners)
                        await has("retired:",(0,145,1180,740))
                        await click("another",(0,145,1180,740))
                    proc,win,owner=await launch(valid);await verify_inventory()
                    first,g1=await mount(0,1,1);await release(first)
                    second,g2=await mount(1,2,2)
                    assert g1!=g2 and first.presentation is second.presentation and host.workspaces.native_window_owners[valid[0]] is owner
                    # Real ordinary Chart stream revokes presentation and actual module.
                    b,stamp=await bridge(p)
                    try:
                        url=base+f"/m/chart/streams/chart/{valid[2][0]['chartId']}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":valid[0]})
                        async with websockets.connect(url) as normal:
                            await normal.recv()
                            await until(lambda:owner.revoked.is_set() and second.revoked.is_set() and not host.workspaces.native_chart_module_owners)
                            await has("refused:",(0,145,1180,740))
                            capture().save(output/"TalyxShell-Stage36-ordinary-revoked.png")
                    finally:await b.close()
                    await close()
                    proc,win,owner=await launch(valid);await verify_inventory()
                    third,g3=await mount(0,3,1)
                    pid=p.process("chart").endpoint.pid
                    await p.process("chart").restart()
                    await until(lambda:third.revoked.is_set() and not host.workspaces.native_chart_module_owners)
                    await until(lambda:p.process("chart").endpoint and p.process("chart").endpoint.pid!=pid and p.process("chart").state=="ready")
                    # Catalog may report unavailable, reload, or refused; none
                    # may keep the old active read scope visible.
                    await asyncio.sleep(4)
                    capture().save(output/"TalyxShell-Stage36-worker-retired.png")
                    assert not any(r["text"].lower()=="epoch" for r in words(capture(),(0,145,1180,740))),words(capture(),(0,145,1180,740))
                    await close()
                    assert image(valid)==before and admission_state(d/"data")=="clear"
                    proc,win,owner=await launch(valid);await verify_inventory()
                    fourth,g4=await mount(0,4,1)
                    assert len({g1,g2,g3,g4})==4 and p.process("chart").endpoint.pid!=pid
                    await close()
                    assert fourth.revoked.is_set() and image(valid)==before and host.workspaces.is_open(valid[0])
                    # One committed read per real worker generation, never a
                    # heartbeat document read, retry or write.
                    for gen in (g1,g2,g3,g4):
                        group=[o for o in operations if o["generation"]==gen]
                        assert sum(o["op"]=="commit" for o in group)==1 and all(not o["writeAuthorized"] for o in group),group
                    (output/"proof.json").write_text(json.dumps({"pin":PIN,"actualFences":operations,
                        "samePresentationSequentialScopes":True,"ordinaryRevocation":True,"actualWorkerRestart":True,
                        "fourDistinctModuleGenerations":True,"rawSnapshotAndRowsUnchanged":True,"mountedEditorCount":0,
                        "productionWriter":False,"screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")}},indent=2)+"\n")
                    print("PASS actual mounted read-only scope, remount generation, ordinary revoke, worker restart and raw unchanged.",flush=True)
                finally:NativeOperationFence.apply=apply
    finally:
        if proc and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

if __name__=="__main__":asyncio.run(main())

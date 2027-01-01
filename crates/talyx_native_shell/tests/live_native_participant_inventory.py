"""Actual default native writer readiness gate: persisted multi-panel inventory only.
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
from PIL import Image
from Xlib import X,display,protocol
from Xlib.ext import xtest

PIN="c15cf376e7a98d58f3ff3433af0e78ba8af507a3"

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_PARTICIPANTS")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    conn=display.Display();root=conn.screen().root;proc=None;exact_reads=[]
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
                mixed=await fixture("Mixed saved panels","mixed")
                duplicate=await fixture("Duplicate saved Charts","duplicate")
                def image(scope):
                    ws,saved,_=scope
                    with closing(sqlite3.connect((d/"data"/CHART_DATABASE).as_uri()+"?mode=ro",uri=True)) as db:
                        db.execute("PRAGMA query_only=ON")
                        rows=db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
                    return host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes(),rows
                before={x[0]:image(x) for x in (valid,mixed,duplicate)}
                # Observe only actual Host-to-official-worker native-save-check
                # requests; never log route secret/headers or modify responses.
                post=httpx.AsyncClient.post
                async def traced(client,url,*args,**kwargs):
                    if str(url).endswith("/charts/native-save-check"):
                        result=await post(client,url,*args,**kwargs)
                        exact_reads.append({"charts":kwargs["json"]["charts"],"status":result.status_code})
                        return result
                    return await post(client,url,*args,**kwargs)
                httpx.AsyncClient.post=traced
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
                            raise AssertionError((label,words(capture(),box),exact_reads))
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
                    proc,win,owner=await launch(valid)
                    await review()
                    capture().save(output/"TalyxShell-Stage35-inventory-review.png")
                    assert not exact_reads
                    await click("Confirm",(0,155,1000,550))
                    await has("verified:",(0,150,1100,550))
                    assert exact_reads==[{"charts":valid[2],"status":200}],exact_reads
                    capture().save(output/"TalyxShell-Stage35-inventory-verified.png")
                    assert host.workspaces.native_window_owners[valid[0]] is owner
                    assert not host.workspaces.native_chart_module_owners and not host.workspaces.native_writer_reservations
                    assert image(valid)==before[valid[0]] and admission_state(d/"data")=="clear"
                    # Actual ordinary Chart stream revokes the same presentation
                    # and removes the old verified inventory result.
                    b,stamp=await bridge(p)
                    try:
                        url=base+f"/m/chart/streams/chart/{valid[2][0]['chartId']}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":valid[0]})
                        async with websockets.connect(url) as normal:
                            await normal.recv();await until(lambda:owner.revoked.is_set())
                            await has("refused:",(0,145,1180,550))
                            capture().save(output/"TalyxShell-Stage35-inventory-revoked.png")
                    finally:await b.close()
                    await close()
                    # Genuine actual unsupported participant and duplicate panel
                    # ownership: the native gate never issues a Host check.
                    for scope,label,name in ((mixed,"unsupported","mixed"),(duplicate,"Duplicate","duplicate")):
                        proc,win,owner=await launch(scope);await review();await has(label,(0,145,1100,550))
                        capture().save(output/f"TalyxShell-Stage35-{name}-blocked.png")
                        await click("Confirm",(0,145,1000,600)) # disabled
                        await has(label,(0,145,1100,550))
                        assert len(exact_reads)==1 and image(scope)==before[scope[0]]
                        assert not host.workspaces.native_chart_module_owners and not host.workspaces.native_writer_reservations
                        await close()
                    # Original hidden third Chart row, absent from both saved
                    # panels, must be rejected by genuine worker inventory.
                    hidden=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=valid[0])
                    hidden_image=image(valid)
                    assert hidden_image[0]==before[valid[0]][0] and len(hidden_image[1])==3
                    proc,win,owner=await launch(valid);await review();await click("Confirm",(0,145,1000,550))
                    await has("refused:",(0,145,1100,550))
                    capture().save(output/"TalyxShell-Stage35-hidden-blocked.png")
                    assert len(exact_reads)==2 and exact_reads[1]["charts"]==valid[2] and exact_reads[1]["status"]!=200
                    assert image(valid)==hidden_image and not host.workspaces.native_chart_module_owners
                    await close()
                    assert all(host.workspaces.is_open(x[0]) for x in (valid,mixed,duplicate))
                    assert image(mixed)==before[mixed[0]] and image(duplicate)==before[duplicate[0]]
                    assert image(valid)==hidden_image and admission_state(d/"data")=="clear"
                    # Receipt IDs synthetic, no private headers/session/generation.
                    (output/"proof.json").write_text(json.dumps({"pin":PIN,"actualHostWorkerReads":exact_reads,
                        "twoCompletePanelsVerified":True,"mixedAndDuplicateBlockedBeforeHostRead":True,
                        "hiddenUnsavedWorkerRefused":True,"ordinaryPriority":True,"mountedEditorCount":0,
                        "rawSnapshotAndRowsUnchanged":True,"productionWriter":False,
                        "screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")}},indent=2)+"\n")
                    print("PASS exact original Host persisted multi-panel inventory, mixed/duplicate refused before worker read, hidden row rejected, ordinary revoke, no mounted editor/write and raw unchanged.",flush=True)
                finally:httpx.AsyncClient.post=post
    finally:
        if proc and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

if __name__=="__main__":asyncio.run(main())

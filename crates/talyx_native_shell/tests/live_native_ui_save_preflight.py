"""Actual eframe saved-state diagnostic on existing live native presentation.
Only synthetic disposable Host/official Chart, original worker, no native writes.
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
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_embed_pin import market_source
from live_native_chart_module import bridge
from live_native_module_attention import words,until
from talyx_sdk.native_module import NativeOperationFence
from talyx_sdk.native_save_fence import admission_state,CHART_DATABASE
from PIL import Image
from Xlib import X,display,protocol
from Xlib.ext import xtest

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_UI_PREFLIGHT")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    conn=display.Display();root=conn.screen().root;proc=None;trace=[]
    try:
        with tempfile.TemporaryDirectory(prefix="talyx-ui-save-preflight-") as folder:
            d=Path(folder);official=prepare(d/"modules",("market",))
            entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
            (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
            async with running(d,official_root=official,wait=("market","chart")) as p:
                host=p.host;ws=await p.workspace("Saved-state fixture")
                chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                cid,rev=chart["chartId"],chart["revision"]
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
                opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                        "revisions":{cid:rev},"unknown":[None,{"keep":True}]}}
                saved=await host.workspaces.save({"name":"Saved-state fixture","workspace":window_state(
                    {"id":"chart-panel","kind":"module:chart","state":opaque})},ws)
                snapshot=host.workspaces._snapshot_path(saved["snapshotId"])
                def image():
                    with closing(sqlite3.connect((d/"data"/CHART_DATABASE).as_uri()+"?mode=ro",uri=True)) as db:
                        db.execute("PRAGMA query_only=ON")
                        rows=db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
                    return snapshot.read_bytes(),rows
                before=image()
                # Observe the original Host's actual operation fence. The
                # original method runs unmodified, worker separately validates
                # each receipt through the genuine private stream.
                apply=NativeOperationFence.apply
                def traced(fence,operation):
                    result=apply(fence,operation)
                    owner=host.workspaces.native_chart_module_owners.get(ws)
                    assert owner is not None and owner.presentation is host.workspaces.native_window_owners.get(ws)
                    assert owner.chart_id==cid and result["writeAuthorized"] is False
                    assert operation.action=="read_chart"
                    trace.append({"sequence":operation.sequence,"op":operation.op,"action":operation.action,
                                  "confirmed":operation.confirmed,"revision":operation.chartRevision,
                                  "presentationGeneration":owner.presentation.generation})
                    return result
                NativeOperationFence.apply=traced
                try:
                    base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}/"
                    async def launch():
                        process=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_GUI_BINARY"],
                            "--host",base+"/ws/bridge","--origin",origin,"--open-snapshot",saved["snapshotId"],
                            env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                        win=await until(lambda:next((w for w in root.query_tree().children
                            if "TALYX" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable),None))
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
                            raise AssertionError((label,box,words(capture(),box),trace))
                    async def click_at(x,y):
                        pt=root.translate_coords(win,round(x),round(y))
                        xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y);xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                        await asyncio.sleep(.08);xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.4)
                    async def click(label,box=(0,0,1180,760)):
                        r=await has(label,box);await click_at(r["x"]+r["w"]/2,r["y"]+r["h"]/2)
                    async def close():
                        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
                        win.send_event(event,event_mask=0);conn.sync()
                        assert await asyncio.wait_for(proc.wait(),15)==0
                        await until(lambda:not host.workspaces.native_window_owners and not host.workspaces.native_chart_module_owners and not host.workspaces.native_chart_previews)
                    proc,win,owner=await launch()
                    await click("Inspect",(0,175,600,400));await click("Open",(0,225,900,420))
                    observer=await until(lambda:host.workspaces.native_chart_previews.get(ws))
                    assert host.workspaces.native_window_owners[ws] is owner and not host.workspaces.sessions
                    # Real active observer is retired by explicit user diagnostic
                    # entry, not impersonated or force-closed on Host.
                    await click("Verify",(0,45,1180,155))
                    await has("diagnostic",(0,100,1180,300))
                    await until(lambda:ws not in host.workspaces.native_chart_previews)
                    assert observer.revoked.is_set() and host.workspaces.native_window_owners[ws] is owner
                    assert not trace and image()==before
                    capture().save(output/"TalyxShell-Stage33-confirm-read-only.png")
                    await click_at(113,276) # actual captured button x31..195,y262..291, not explanatory text
                    await has("verified",(0,130,900,440))
                    await has("authorization:",(0,130,1000,500))
                    capture().save(output/"TalyxShell-Stage33-verified-read-only.png")
                    await until(lambda:ws not in host.workspaces.native_chart_module_owners)
                    assert [(x["sequence"],x["op"],x["confirmed"]) for x in trace]==[(1,"prepare",None),(2,"commit",True),(3,"prepare",None),(4,"commit",True)]
                    assert {x["presentationGeneration"] for x in trace}=={owner.generation}
                    assert host.workspaces.native_window_owners[ws] is owner
                    assert not host.workspaces.native_writer_reservations and not host.workspaces.sessions
                    assert image()==before and admission_state(d/"data")=="clear"
                    # Actual ordinary stream wins over same native presentation.
                    # The diagnostic result must not remain a current receipt.
                    b,stamp=await bridge(p)
                    try:
                        url=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":ws})
                        async with websockets.connect(url) as normal:
                            await normal.recv()
                            await until(lambda:owner.revoked.is_set())
                            await has("refused:",(0,125,1100,450))
                            capture().save(output/"TalyxShell-Stage33-ordinary-revoked.png")
                            assert image()==before
                    finally:await b.close()
                    await close()
                    # Genuine hidden unsaved Chart in same disposable workspace.
                    # The Host inventory check must refuse before any module
                    # prepare/capture; no adoption, delete, save or retry.
                    draft=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                    hidden=image()
                    assert hidden[0]==before[0] and len(hidden[1])==2
                    proc,win,new_owner=await launch()
                    assert new_owner is not owner
                    await click("Verify",(0,45,1180,155))
                    await click_at(113,276) # actual captured button x31..195,y262..291, not explanatory text
                    await has("refused:",(0,125,1180,450))
                    capture().save(output/"TalyxShell-Stage33-hidden-unsaved-refused.png")
                    assert len(trace)==4 and not host.workspaces.native_chart_module_owners
                    assert image()==hidden and admission_state(d/"data")=="clear"
                    await close()
                    assert host.workspaces.is_open(ws) and image()==hidden
                    assert (await host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][0]["state"]==opaque
                    for row in trace:row.pop("presentationGeneration") # no session/generation token in proof
                    proof={"source":"actual original Host/official Chart+synthetic Market, actual default native eframe",
                           "samePresentation":True,"readOperations":trace,"localObserverRetired":True,"ordinaryPriority":True,
                           "hiddenUnsavedRefusedBeforeAnyModuleOperation":True,"snapshotBytesUnchanged":True,
                           "rawChartRowsUnchangedAcrossDiagnostics":True,"hostWorkspaceRemainsOpen":True,
                           "noNativeWriter":True,"screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")}}
                    (output/"proof.json").write_text(json.dumps(proof,indent=2)+"\n")
                    print("PASS actual native saved read-only diagnostic, same presentation and actual two scoped confirmed reads; ordinary revocation and hidden unsaved refusal, exact raw rows/snapshot unchanged.",flush=True)
                finally:NativeOperationFence.apply=apply
    finally:
        if proc and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

if __name__=="__main__":asyncio.run(main())

"""Actual Shell observer replay compatibility and stopped ordinary replay wire.

Only disposable ordinary Host test session performs original replay commands
to RECORD its genuine frames. Native preview cannot be the replay owner.
After Host shutdown, the actual native Canvas fixture reads exact groups
without a network, preserving split frame boundaries. No synthetic replay
frames, Shell commands, live provider or production write.
"""
from __future__ import annotations
import argparse
import asyncio
from contextlib import closing
from datetime import datetime,timedelta,timezone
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
from websockets.exceptions import ConnectionClosed,InvalidStatus

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import wait_for
from live_native_chart_embed_pin import market_source

def is_bars(f,replay):
    return f.get("type")=="bars" and f.get("op")=="replace" and f.get("replay",False)==replay and f.get("time")
def is_replay(f,active):
    return f.get("type")=="replay" and f.get("active")==active
def is_indicator(f,replay):
    return f.get("type")=="indicator" and f.get("op")=="replace" and f.get("replay",False)==replay and f.get("meta")
async def collect(socket,predicate):
    frames=[]
    async with asyncio.timeout(40):
        while not predicate(frames):
            f=json.loads(await socket.recv())
            if set(f)=={"end"} or f.get("type")=="indicator_error":raise AssertionError(f)
            assert len(frames)<32,"Unbounded fixture recording"
            frames.append(f)
    return frames
def last(frames,predicate):
    return next(f for f in reversed(frames) if predicate(f))

def preview_url(p,stamp,saved,cid):
    module=next(m for m in p.host.definitions() if m["id"]=="chart")
    q={"talyx-session":stamp["session"],"talyx-workspace":saved["workspaceId"],
        "talyx-preview-snapshot":saved["snapshotId"],"talyx-preview-revision":saved["revision"],
        "talyx-preview-boot":stamp["bootId"],"talyx-preview-pid":module["pid"],"talyx-preview-digest":module["digest"]}
    return f"ws://127.0.0.1:{p.port}/m/chart/streams/native-preview/{cid}?"+urlencode(q),module

async def actual_recording(d):
    official=prepare(d/"modules",("market",))
    entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
    (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
    async with running(d,official_root=official,wait=("market","chart")) as p:
        ws=await p.workspace("Replay recording · synthetic fixture")
        chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m",
            "indicators":[{"name":"sma","params":{"period":5}}]}},workspace=ws)
        chart=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":chart["chartId"],"baseRevision":chart["revision"],
            "changes":[{"kind":"drawing","tool":"hline","points":[{"time":(datetime.now(timezone.utc)-timedelta(minutes=150)).isoformat(),"price":117.0}]}]}},workspace=ws)
        cid,rev=chart["chartId"],chart["revision"]
        await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
        state=window_state({"id":"chart","kind":"module:chart","state":{"panelType":"chart.main","state":{
            "version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},"revisions":{cid:rev},"opaque":[None,"recorded-only"]}}})
        saved=await p.host.workspaces.save({"name":"Replay recording · synthetic fixture","workspace":state},ws)
        path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
        def rows():
            with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                db.execute("PRAGMA query_only=ON")
                return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
        original=rows();assert len(original)==1
        origin=f"http://127.0.0.1:{p.port}";base=f"ws://127.0.0.1:{p.port}"
        chunks=[]
        async with websockets.connect(base+"/ws/bridge",origin=origin) as preview_bridge:
            stamp=json.loads((await preview_bridge.recv()).split(b"\n")[0])
            url,module=preview_url(p,stamp,saved,cid)
            async with websockets.connect(url) as preview:
                live=await collect(preview,lambda fs:any(is_replay(f,False) for f in fs) and any(is_bars(f,False) for f in fs))
                assert not any(is_replay(f,True) for f in live)
                lease=p.host.workspaces.native_chart_previews[ws]
                assert lease.chart_id==cid and lease.module_valid()
                # Genuine ordinary pre-shown stream always revokes the preview.
                async with websockets.connect(base+"/ws/bridge",origin=origin) as ordinary_bridge:
                    ordinary_stamp=json.loads((await ordinary_bridge.recv()).split(b"\n")[0])
                    session=ordinary_stamp["session"]
                    query=urlencode({"talyx-session":session,"talyx-workspace":ws})
                    async with websockets.connect(base+f"/m/chart/streams/chart/{cid}?"+query) as ordinary:
                        initial=await collect(ordinary,lambda fs:any(is_replay(f,False) for f in fs)
                            and any(is_bars(f,False) for f in fs) and any(is_indicator(f,False) for f in fs))
                        initial_bars=last(initial,lambda f:is_bars(f,False))
                        assert len(initial_bars["time"])==160 and not initial_bars.get("partial")
                        doc=last(initial,lambda f:f.get("type")=="document")
                        assert doc["revision"]==rev and doc["document"]["id"]==cid
                        await wait_for(lambda:lease.revoked.is_set() and not p.host.workspaces.native_chart_previews)
                        chunks.append({"name":"ordinary_initial","frames":initial})
                        # Ordinary session only. Native preview receives no
                        # application message and is no longer admitted.
                        async with httpx.AsyncClient(timeout=30,trust_env=False) as client:
                            async def command(name,value):
                                result=await client.post(origin+"/m/chart/replay/"+name,
                                    headers={"x-talyx-workspace":ws,"x-talyx-session":session},
                                    json={"chartId":cid,"syncChartIds":[],**value})
                                assert result.status_code==200,result.text
                            await command("start",{"at":initial_bars["time"][60]})
                            start_pending=await collect(ordinary,lambda fs:any(is_bars(f,True) for f in fs))
                            assert not any(is_replay(f,True) for f in start_pending),start_pending
                            start_coherent=await collect(ordinary,lambda fs:any(is_replay(f,True) for f in fs)
                                and any(is_indicator(f,True) for f in fs))
                            replay_bars=last(start_pending,lambda f:is_bars(f,True))
                            replay_state=last(start_coherent,lambda f:is_replay(f,True))
                            assert 0<len(replay_bars["time"])<160 and replay_state["at"]==replay_bars["time"][-1]
                            chunks.extend([{"name":"start_pending","frames":start_pending},{"name":"start_coherent","frames":start_coherent}])
                            # Real ordinary owner conflicts with a new native preview.
                            async with websockets.connect(base+"/ws/bridge",origin=origin) as conflicting:
                                other=json.loads((await conflicting.recv()).split(b"\n")[0])
                                bad,_=preview_url(p,other,saved,cid)
                                try:
                                    async with websockets.connect(bad) as denied:
                                        await denied.recv()
                                        raise AssertionError("Native preview admitted during ordinary replay")
                                except (InvalidStatus,ConnectionClosed) as exc:
                                    print("Actual ordinary replay owns flow; native preview refused",type(exc).__name__,flush=True)
                            await command("stop",{})
                            stop_pending=await collect(ordinary,lambda fs:any(is_replay(f,False) for f in fs))
                            assert not any(is_bars(f,False) for f in stop_pending),stop_pending
                            stop_coherent=await collect(ordinary,lambda fs:any(is_bars(f,False) for f in fs)
                                and any(is_indicator(f,False) for f in fs))
                            assert len(last(stop_coherent,lambda f:is_bars(f,False))["time"])==160
                            chunks.extend([{"name":"stop_pending","frames":stop_pending},{"name":"stop_coherent","frames":stop_coherent}])
                            # Leave a genuine ordinary replay active when the
                            # ordinary socket closes. The next independently
                            # admitted preview must be fresh live, not restored
                            # from stored document or the previous flow.
                            await command("start",{"at":initial_bars["time"][60]})
                            await collect(ordinary,lambda fs:any(is_replay(f,True) for f in fs) and any(is_bars(f,True) for f in fs))
                        assert path.read_bytes()==before and rows()==original
                    await wait_for(lambda:not p.host.workspaces.chart_window_streams and not p.host.workspaces.native_chart_previews)
            # Native preview cannot inherit ordinary replay state from saved
            # document: actual new observer reports full current window.
            async with websockets.connect(url) as fresh:
                frames=await collect(fresh,lambda fs:any(is_replay(f,False) for f in fs) and any(is_bars(f,False) for f in fs))
                assert not any(is_replay(f,True) or is_bars(f,True) for f in frames)
                assert len(last(frames,lambda f:is_bars(f,False))["time"])==160
                assert p.host.workspaces.native_chart_previews[ws].chart_id==cid
                print("Actual new native preview after ordinary active replay close: full live window, no restored replay",flush=True)
        await wait_for(lambda:not p.host.workspaces.native_chart_previews)
        assert path.read_bytes()==before and rows()==original and not p.host.workspaces.sessions
        scope={k:saved[k] for k in ("snapshotId","workspaceId","name","savedAt","revision")};scope["summary"]=saved.get("summary")
        record={"scope":scope,"chartId":cid,"revision":rev,"bootId":stamp["bootId"],"chartPid":module["pid"],
                "chartDigest":module["digest"],"stopped":True,"chunks":chunks}
        evidence={"ordinaryInitialBars":160,"replayBars":len(replay_bars["time"]),"replayAt":replay_state["at"],
                  "recordedGroupTypes":[[f["type"] for f in c["frames"]] for c in chunks],
                  "previewRevokedByOrdinary":True,"ordinaryReplayDeniedNewPreview":True,"freshPreviewLiveAfterReplayClose":True,
                  "rawSavedSnapshotAndChartRowsUnchanged":True,"snapshotSHA256":hashlib.sha256(before).hexdigest()}
        print("Actual ordinary-flow recording",evidence,flush=True)
    def unchanged():return path.read_bytes()==before and rows()==original
    assert unchanged()
    return record,evidence,unchanged

async def gui(d,recording,evidence,output):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image
    conn=display.Display();root=conn.screen().root
    proc=await asyncio.create_subprocess_exec(os.environ["TALYX_REPLAY_FIXTURE_GUI"],env=dict(os.environ,
        TALYX_REPLAY_RECORDING_FILE=str(recording),TALYX_NATIVE_DISPOSABLE_REPLAY_RECORDING="yes",LIBGL_ALWAYS_SOFTWARE="1"))
    report=d/"replay-report.json"
    def status():
        try:return json.loads(report.read_text())
        except (FileNotFoundError,ValueError):return {}
    try:
        await wait_for(lambda:status().get("state",{}).get("closedBars")==160 or proc.returncode is not None)
        assert proc.returncode is None
        win=next(w for w in root.query_tree().children if "Recorded replay fixture" in (w.get_wm_name() or ""))
        await wait_for(lambda:win.get_attributes().map_state==X.IsViewable or proc.returncode is not None)
        assert proc.returncode is None
        # On bare Xvfb the initial eframe UI report can precede X MapNotify.
        # Keep the disposable window fully visible before native capture.
        win.configure(x=0,y=0);conn.sync();await asyncio.sleep(.5)
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        def capture():
            geo=win.get_geometry();snap=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            image=Image.frombytes("RGB",(geo.width,geo.height),snap.data,"raw","BGRX")
            assert image.size==(1180,760)
            return image
        def colored(image):
            # Actual price-pane pixels, excluding all fixture/status UI.
            return sum(max(rgb)>95 and max(rgb)-min(rgb)>55 for rgb in image.crop((25,210,1070,700)).getdata())
        async def advance(i):
            x,y=status()["button"];p=root.translate_coords(win,round(x),round(y))
            xtest.fake_input(conn,X.MotionNotify,x=p.x,y=p.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.1)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync()
            await wait_for(lambda:status().get("index")==i or proc.returncode is not None)
            assert proc.returncode is None
            await asyncio.sleep(.3)
            return status()["state"], capture()
        initial=status()["state"]
        assert initial["loaded"] and initial["closedBars"]==160 and initial["canonical"] and initial["backendOutputs"]>=1
        assert initial["storedDrawings"]>=1
        image=capture();counts=[colored(image)];assert counts[-1]>500
        states=[initial]
        for i in range(1,5):
            state,image=await advance(i);states.append(state);counts.append(colored(image))
            assert state["canonical"] and not state["error"],state
            if i in (1,3):
                assert state["pending"] and not state["loaded"] and state["closedBars"]==0 and state["renderedBars"]==0
                assert state["backendOutputs"]==0 and state["storedDrawings"]==0 and state["lastClose"] is None
                assert counts[-1]==0,counts
                if i==1:image.save(output/"TalyxShell-Stage28-replay-pending.png")
            else:
                assert not state["pending"] and state["loaded"] and state["backendOutputs"]>=1
                assert state["closedBars"]==(evidence["replayBars"] if i==2 else 160),state
                assert state["replay"]==(i==2) and state["renderedBars"]>=state["closedBars"]
                assert counts[-1]>200,counts
                image.save(output/("TalyxShell-Stage28-replay-coherent.png" if i==2 else "TalyxShell-Stage28-live-restored.png"))
        print("Actual Canvas renderer split ordinary frames: withheld pending price/overlays/toolbar, restored coherent replay and live",
            {"states":states,"coloredPlotPixels":counts},flush=True)
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        return {"renderStates":states,"coloredPlotPixels":counts}
    finally:
        conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def main():
    parser=argparse.ArgumentParser();parser.add_argument("output",type=Path);parser.add_argument("--recording-only",action="store_true");args=parser.parse_args()
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_REPLAY_RECORDING")=="yes"
    output=args.output.resolve();output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="talyx-native-replay-recording-") as directory:
        d=Path(directory)
        record,evidence,unchanged=await actual_recording(d)
        payload=json.dumps(record,separators=(",",":")).encode()
        p=d/"ordinary-replay-recording.json"
        with os.fdopen(os.open(p,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"wb") as f:f.write(payload)
        evidence["recordingSHA256"]=hashlib.sha256(payload).hexdigest();evidence["stoppedBeforeGUI"]=True
        if not args.recording_only:
            evidence.update(await gui(d,p,evidence,output))
            assert p.read_bytes()==payload and unchanged()
            (output/"replay-proof.json").write_text(json.dumps(evidence,indent=2)+"\n")
        print("Actual replay recording/observer compatibility verified",evidence,flush=True)
if __name__=="__main__":asyncio.run(main())

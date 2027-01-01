"""Actual original Host sequential saved Chart recordings -> stopped native
two-scene Shell Dock fixture. Explicit local layout membership, no second
production observer, no traffic after native launch; shared Chart owns links.
"""
from __future__ import annotations
import argparse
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
from live_native_chart_module import wait_for
from live_native_chart_embed_pin import market_source

async def capture_recording(p,ws,saved,panel,chart):
    cid,revision=chart["chartId"],chart["revision"]
    assert not p.host.workspaces.native_chart_previews
    origin=f"http://127.0.0.1:{p.port}"
    base=f"ws://127.0.0.1:{p.port}"
    frames=[]
    async with websockets.connect(base+"/ws/bridge",origin=origin) as bridge:
        stamp=json.loads((await bridge.recv()).split(b"\n")[0])
        module=next(m for m in p.host.definitions() if m["id"]=="chart")
        q={"talyx-session":stamp["session"],"talyx-workspace":ws,
            "talyx-preview-snapshot":saved["snapshotId"],"talyx-preview-revision":saved["revision"],
            "talyx-preview-boot":stamp["bootId"],"talyx-preview-pid":module["pid"],"talyx-preview-digest":module["digest"]}
        async with websockets.connect(base+f"/m/chart/streams/native-preview/{cid}?"+urlencode(q)) as socket:
            document=False
            async with asyncio.timeout(25):
                while True:
                    item=json.loads(await socket.recv())
                    if item.get("type")=="document":
                        assert item["document"]["id"]==cid and item["revision"]==revision
                        assert item["document"]["series"]["capability"]=="ohlcv"
                        document=True;frames.append(item)
                    elif item.get("type") in ("replay","price_format","status"):
                        if len(frames)<6:frames.append(item)
                    elif item.get("type")=="bars" and item.get("op")=="replace" and len(item["time"])==160:
                        assert document and not item.get("replay",False) and not item.get("partial",False)
                        frames.append(item);break
                    elif set(item)=={"end"}:raise AssertionError(item)
            lease=p.host.workspaces.native_chart_previews[ws]
            assert lease.chart_id==cid and lease.module_valid() and not lease.revoked.is_set()
            assert len(p.host.workspaces.native_chart_previews)==1 and not p.host.workspaces.sessions
    await wait_for(lambda:not p.host.workspaces.native_chart_previews)
    return {"panelId":panel,"chartId":cid,"revision":revision,"frames":frames}

async def actual_recordings(d):
    official=prepare(d/"modules",("market",))
    entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
    (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
    async with running(d,official_root=official,wait=("market","chart")) as p:
        ws=await p.workspace("Stopped layout · two synthetic Chart recordings")
        a=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
        b=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
        b=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":b["chartId"],"baseRevision":b["revision"],
            "changes":[{"kind":"chart_type","chartType":"line"}]}},workspace=ws)
        await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":c["chartId"],"revision":c["revision"]} for c in (a,b)]})
        panels=[]
        for i,c in enumerate((a,b)):
            cid=c["chartId"]
            panels.append({"id":f"panel-{i}","kind":"module:chart","state":{"panelType":"chart.main","state":{
                "version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},"revisions":{cid:c["revision"]},
                "opaque":{"keep":[None,"recorded-only"]}}}})
        state=window_state(*panels)
        saved=await p.host.workspaces.save({"name":"Stopped layout · two synthetic Chart recordings","workspace":state},ws)
        path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
        def rows():
            with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                db.execute("PRAGMA query_only=ON")
                return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
        original=rows();assert len(original)==2
        layout=await p.host.workspaces.load(saved["snapshotId"])
        records=[]
        for panel,chart in zip(panels,(a,b)):
            records.append(await capture_recording(p,ws,saved,panel["id"],chart))
            assert not p.host.workspaces.native_chart_previews and rows()==original and path.read_bytes()==before
        assert records[0]["chartId"]!=records[1]["chartId"]
        assert all(len(r["frames"][-1]["time"])==160 for r in records)
        print("Actual one-at-a-time scoped Chart preview recordings",[(r["chartId"],r["revision"],len(r["frames"])) for r in records],flush=True)
    # The Host context stops the actual server and original workers BEFORE the
    # example process is launched; no Market or Chart traffic can follow.
    assert path.read_bytes()==before and rows()==original
    snapshot_sha=hashlib.sha256(before).hexdigest()
    def unchanged():
        return path.read_bytes()==before and rows()==original
    return {"layout":layout,"recordings":records,"stopped":True},snapshot_sha,unchanged

async def gui(d,recording,output):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image,ImageChops
    conn=display.Display();root=conn.screen().root
    screen=conn.screen();assert screen.width_in_pixels>=1380 and screen.height_in_pixels>=870
    outside=(screen.width_in_pixels-4,screen.height_in_pixels-4)
    def move_root(x,y):xtest.fake_input(conn,X.MotionNotify,x=x,y=y);conn.sync()
    # Place physical pointer outside the new fixture window BEFORE launch.
    move_root(*outside)
    proc=await asyncio.create_subprocess_exec(os.environ["TALYX_LAYOUT_FIXTURE_GUI"],env=dict(os.environ,
        TALYX_LAYOUT_RECORDING=str(recording),TALYX_NATIVE_DISPOSABLE_LAYOUT="yes",LIBGL_ALWAYS_SOFTWARE="1"))
    report=d/"layout-report.json"
    def status():
        try:return json.loads(report.read_text())
        except (FileNotFoundError,ValueError):return {}
    try:
        await wait_for(lambda:status().get("frame",0)>=2 or proc.returncode is not None)
        assert proc.returncode is None
        win=next(w for w in root.query_tree().children if "Stopped layout fixture" in (w.get_wm_name() or ""))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        def capture():
            geo=win.get_geometry();snap=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            image=Image.frombytes("RGB",(geo.width,geo.height),snap.data,"raw","BGRX")
            assert image.size==(1280,800),image.size
            return image
        def move_inside(point):
            p=root.translate_coords(win,round(point[0]),round(point[1]));move_root(p.x,p.y)
        def plot(image,box):
            # Real peer price-pane pixels, excluding axes and surrounding UI.
            x1,y1,x2,y2=[round(v) for v in box];return image.crop((x1+3,y1+3,x2-3,y2-3))
        def changed_pixels(a,b):
            return sum(rgb!=(0,0,0) for rgb in ImageChops.difference(a,b).getdata())
        await asyncio.sleep(.8)
        initial=status();assert initial["stopped"] and not initial["peer"] and not initial["leftPeer"]
        assert [p["bars"] for p in initial["panes"]]==[160,160]
        assert all(p["canonical"] for p in initial["panes"])
        assert initial["panes"][0]["chartId"]!=initial["panes"][1]["chartId"]
        base_image=capture();box=initial["panes"][1]["plot"]
        # ONE physical XTEST motion into the source. No click, timer/tick,
        # further input, transport or polling that invokes the GUI.
        move_inside(initial["panes"][0]["point"])
        await wait_for(lambda:status().get("peer") is True or proc.returncode is not None)
        assert proc.returncode is None
        await asyncio.sleep(.35)
        linked=status();assert linked["peer"] and not linked["leftPeer"] and linked["samples"]==1
        # X11 may first report the exact pre-launch outside pointer position
        # on EnterNotify, then repeat the single in-window coordinate. Retain
        # every raw notification; only one distinct in-window position is
        # permitted, and the outside coordinate must precede it.
        outside_local=win.translate_coords(root,*outside)
        old=[float(outside_local.x),float(outside_local.y)]
        target=[float(round(v)) for v in initial["panes"][0]["point"]]
        entered=linked["rawCoordinates"][initial["rawMoves"]:]
        assert len(entered)==linked["rawMoves"]-initial["rawMoves"] and target in entered,(initial,linked)
        first=entered.index(target)
        assert entered[:first]==[old]*first and entered[first:]==[target]*(len(entered)-first),(old,target,entered)
        assert linked["physicalMoves"]==initial["physicalMoves"]+(2 if first else 1),(initial,linked)
        assert linked["crosshairChanges"]==initial["crosshairChanges"]+1
        assert linked["requestedRepaints"]==initial["requestedRepaints"]+1
        assert linked["lastPeerFrame"]==linked["lastDispatchFrame"]+1,linked
        peer_image=capture();paint_delta=changed_pixels(plot(base_image,box),plot(peer_image,box))
        assert paint_delta>100,paint_delta
        peer_image.save(output/"TalyxShell-Stage27-linked-stopped-layout.png")
        # ONE physical departure. No second movement, no market frame.
        move_root(*outside)
        await wait_for(lambda:status().get("peer") is False and status().get("lastClearFrame",0)>linked["lastPeerFrame"])
        await asyncio.sleep(.35)
        cleared=status()
        assert not cleared["peer"] and not cleared["leftPeer"] and cleared["samples"]==0
        assert cleared["physicalLeaves"]==linked["physicalLeaves"]+1,(linked,cleared)
        assert all(pos==old for pos in cleared["rawCoordinates"][linked["rawMoves"]:]),(old,linked,cleared)
        assert cleared["crosshairChanges"]==linked["crosshairChanges"]+1
        assert cleared["requestedRepaints"]==linked["requestedRepaints"]+1
        assert cleared["lastClearFrame"]==cleared["lastDispatchFrame"]+1,cleared
        clear_image=capture();clear_delta=changed_pixels(plot(base_image,box),plot(clear_image,box))
        assert clear_delta<30,clear_delta
        clear_image.save(output/"TalyxShell-Stage27-cleared-stopped-layout.png")
        assert [p["frames"] for p in initial["panes"]]==[p["frames"] for p in linked["panes"]]==[p["frames"] for p in cleared["panes"]]
        print("Physical move/leave: peer next-frame paint and clear, one conditional follow-up each, no extra input or data",
            {"moveFrames":(linked["lastDispatchFrame"],linked["lastPeerFrame"]),
             "leaveFrames":(cleared["lastDispatchFrame"],cleared["lastClearFrame"]),"rawEnterCoordinates":entered,"peerPixelDelta":paint_delta,"clearPixelDelta":clear_delta},flush=True)
        # Separate date-range event, after the move/leave proof. One actual
        # wheel notch on the source; shared dispatcher may apply only one
        # remote navigation, with no history or stream fetch.
        move_inside(cleared["panes"][0]["point"]);await asyncio.sleep(.5)
        prior=status()
        xtest.fake_input(conn,X.ButtonPress,4);xtest.fake_input(conn,X.ButtonRelease,4);conn.sync()
        await wait_for(lambda:status().get("lastNavigationApplyFrame",0)>prior["lastNavigationApplyFrame"] or proc.returncode is not None)
        assert proc.returncode is None
        await asyncio.sleep(.4)
        navigated=status()
        assert navigated["navigationChanges"]==prior["navigationChanges"]+1,navigated
        assert navigated["lastNavigationApplyFrame"]==navigated["lastNavigationFrame"]+1
        assert navigated["panes"][1]["range"]!=prior["panes"][1]["range"]
        assert [p["frames"] for p in navigated["panes"]]==[p["frames"] for p in initial["panes"]]
        print("Actual single wheel shared date-range navigation after stopped stream proof",
            {"peerBefore":prior["panes"][1]["range"],"peerAfter":navigated["panes"][1]["range"],
             "dispatch":navigated["lastNavigationFrame"],"apply":navigated["lastNavigationApplyFrame"]},flush=True)
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        return {"initial":initial,"linked":linked,"cleared":cleared,"navigated":navigated,
                "peerPixelDelta":paint_delta,"clearPixelDelta":clear_delta,"stoppedBeforeGUI":True}
    finally:
        conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def main():
    parser=argparse.ArgumentParser();parser.add_argument("output",type=Path);parser.add_argument("--recording-only",action="store_true");args=parser.parse_args()
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_LAYOUT")=="yes"
    output=args.output.resolve();output.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="talyx-native-layout-") as directory:
        d=Path(directory)
        value,snapshot_sha,unchanged=await actual_recordings(d)
        payload=json.dumps(value,separators=(",",":")).encode()
        recording=d/"recorded-layout.json"
        with os.fdopen(os.open(recording,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600),"wb") as f:f.write(payload)
        evidence={"recordingSHA256":hashlib.sha256(payload).hexdigest(),"snapshotSHA256":snapshot_sha,
                  "rawSavedSnapshotAndChartRowsUnchanged":True,"recordings":[{"chartId":r["chartId"],"revision":r["revision"],"frames":len(r["frames"])} for r in value["recordings"]],
                  "stoppedBeforeGUI":True}
        print("Actual Host workers stopped, recorded payload SHA",evidence,flush=True)
        if not args.recording_only:
            evidence.update(await gui(d,recording,output))
            assert recording.read_bytes()==payload and unchanged()
            (output/"layout-proof.json").write_text(json.dumps(evidence,indent=2)+"\n")
if __name__=="__main__":asyncio.run(main())

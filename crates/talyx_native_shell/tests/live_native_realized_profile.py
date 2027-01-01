"""Native Shell pin integration: actual official Chart worker and synthetic
tick-only platform Market contract fixture. Never invent profile frames.

The older Shell backend is untagged and must remain pending. The standalone pinned worker lacks the Shell native-preview route. The
positive compatibility lab composes the exact pinned profile implementation
and a three-way wire merge onto a disposable copy of the official Shell
worker, retaining its native-preview/auth/save routes. No production changes.
No production provider, credentials, live exchange, writes or estimated heatmap.
"""
from __future__ import annotations
import argparse
import asyncio
from contextlib import closing
import hashlib
import io
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
from urllib.parse import urlencode

import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import wait_for

PIN="76b210a2190f4f523dc48aed73775dcc338093e4"
PARENT="5afbafaefb43be9a9b6b5a7d32a2cfa8ce72d368"
BASE="4f0ef745dbf40682c6007dbd9a4f99c35f49404f"
N=60
LOOKBACK=50
MARKET_SOURCE=r'''
import math
from vocabulary.instruments import MarketInstrument
BTC=MarketInstrument(venueId="okx",venueName="OKX",symbol="BTC/USDT:USDT",
    displaySymbol="BTC/USDT:USDT",marketType="swap",assetClass="crypto",
    base="BTC",quote="USDT",settle="USDT",contractOrientation="linear",
    calendarId="24_7",currency="USDT").wire_dict()
START = int(time.time() * 1000) // MINUTE * MINUTE - 65 * MINUTE
HISTORY=[]
TICKS=[]
for i in range(60):
    op=50000+320*math.sin(i*.21)+90*math.sin(i*.52)
    close=op+45*math.sin(i*1.5)
    HISTORY.append({"time":START+i*MINUTE,"open":op,"high":max(op,close)+70,
        "low":min(op,close)-65,"close":close,"volume":4+i%7})
    for j in range(5):
        price=round(close+ (j-2)*55.0,1)
        size=round(.08+((i*3+j*5)%19)*.018,5)
        TICKS.append({"time":START+i*MINUTE+5000+j*7000,
            "price":str(price),"size":str(size),
            "notionalUsd":str(round(price*size,2)),
            "side":"long" if (i+j)%3 else "short","eventId":f"fixture-{i}-{j}"})
def tick_columns(start,before,limit):
    rows=[r for r in TICKS if start<=r["time"]<before][-limit:]
    return {"time":[ns(r["time"]) for r in rows],
        **{k:[r[k] for r in rows] for k in ("price","size","notionalUsd","side","eventId")}}
'''
def source(text):
    a=text.index("BTC = ");b=text.index("SESSIONS:",a)
    text=text[:a]+"MINUTE = 60_000\n"+MARKET_SOURCE+"\n"+text[b:]
    text=text.replace("okx:BTC/USDT","okx:BTC/USDT:USDT")
    text=text.replace('    """Older bars."""\n','''    """Closed OHLC or exact tick-only synthetic liquidation history."""
    if input["series"].get("capability")=="liquidations":
        assert input["series"].get("timeframe") is None
        assert input["instrumentId"]==BTC["instrumentId"]
        assert input.get("fill")=="await"
        return {"columns":tick_columns(int(input["start"])//1_000_000,
            int(input["before"])//1_000_000,int(input["limit"])),
            "hasMoreBefore":False,"forming":None,"fill":{"state":"done","problem":None}}
''')
    text=text.replace('"columns": columns(HISTORY),',
        '"columns": (tick_columns(START,START+60*MINUTE,300) if params["series"].get("capability")=="liquidations" else columns(HISTORY)),')
    # Expose only fixture stream kinds to distinguish the original 45s warm
    # OHLC feed retention from a still-attached derivative subscription.
    text=text.replace("SESSIONS: list[asyncio.Queue] = []","SESSIONS: list[asyncio.Queue] = []\nCAPABILITIES = {}")
    text=text.replace("SESSIONS.append(queue)","SESSIONS.append(queue)\n    CAPABILITIES[queue]=params[\"series\"][\"capability\"]")
    text=text.replace("SESSIONS.remove(queue)","SESSIONS.remove(queue)\n        CAPABILITIES.pop(queue,None)")
    text=text.replace('return {"sessions": len(SESSIONS)}','return {"sessions": len(SESSIONS),"liquidations":sum(v=="liquidations" for v in CAPABILITIES.values())}')
    assert "Older bars." not in text and "tick_columns(START" in text
    return text

def pinned_worker(reference,official):
    # Real original Shell worker with its native-preview route. The complete
    # independent Chart worker at PIN lacks this route (Host refuses 4403).
    # Compose exact source *only inside this disposable lab*; no handwritten
    # profile metadata. Wire has an independent Shell NativeSaveCheck change,
    # so preserve both through a real three-way merge from the common main.
    tree=subprocess.check_output(["git","-C",str(ROOT),"archive",PARENT,"modules/chart"])
    with tarfile.open(fileobj=io.BytesIO(tree),mode="r:") as archive:
        archive.extractall(official.parent/"pinned-source",filter="data")
    module=official.parent/"pinned-source/modules/chart"
    def blob(repo,rev,path):
        return subprocess.check_output(["git","-C",str(repo),"show",rev+":modules/chart/"+path])
    impl="backend/derivatives_parts/realized_liquidations.py"
    base=blob(ROOT,BASE,impl);assert (module/impl).read_bytes()==base
    (module/impl).write_bytes(blob(reference,PIN,impl))
    wire="backend/wire.py"
    base_file=official.parent/"wire.base.py";base_file.write_bytes(blob(ROOT,BASE,wire))
    pinned_file=official.parent/"wire.pinned.py";pinned_file.write_bytes(blob(reference,PIN,wire))
    merged=subprocess.check_output(["git","merge-file","--stdout",str(module/wire),str(base_file),str(pinned_file)])
    assert b'"profileWindow"' in merged and b"NativeSaveCheck" in merged
    (module/wire).write_bytes(merged)
    (official/"chart").symlink_to(module,target_is_directory=True)
    assert "profileWindow" in (module/impl).read_text()
    assert "native_preview_stream" in (module/"backend/routes.py").read_text()
    return module

async def probe(p,ws,saved,cid,revision,tagged):
    origin=f"http://127.0.0.1:{p.port}";base=f"ws://127.0.0.1:{p.port}"
    async with websockets.connect(base+"/ws/bridge",origin=origin) as bridge:
        stamp=json.loads((await bridge.recv()).split(b"\n")[0])
        module=next(m for m in p.host.definitions() if m["id"]=="chart")
        q={"talyx-session":stamp["session"],"talyx-workspace":ws,
            "talyx-preview-snapshot":saved["snapshotId"],"talyx-preview-revision":saved["revision"],
            "talyx-preview-boot":stamp["bootId"],"talyx-preview-pid":module["pid"],"talyx-preview-digest":module["digest"]}
        async with websockets.connect(base+f"/m/chart/streams/native-preview/{cid}?"+urlencode(q)) as socket:
            document=bars=profile=None
            async with asyncio.timeout(40):
                while document is None or bars is None or profile is None:
                    item=json.loads(await socket.recv())
                    if item.get("type")=="document":
                        assert item["revision"]==revision and item["document"]["id"]==cid
                        document=item["document"]
                    elif item.get("type")=="bars" and item.get("op")=="replace" and item.get("time"):bars=item
                    elif item.get("type")=="indicator" and item.get("profileRows"):profile=item
                    elif item.get("type")=="indicator_error" or set(item)=={"end"}:raise AssertionError(item)
            lease=p.host.workspaces.native_chart_previews[ws]
            assert lease.chart_id==cid and lease.module_valid()
            assert len(bars["time"])==N and not p.host.workspaces.sessions
            assert document["instrument"]["marketType"]=="swap"
            assert len(document["indicators"])==1
            ind=document["indicators"][0]
            assert ind["definition"]["id"]=="realized_liquidations" and ind["id"]==profile["instanceId"]
            assert profile["op"]=="replace" and profile["time"]==[] and profile["values"]=={}
            assert profile["profileDock"]=="right" and profile["profileColors"]=={"long":"#FF00FFCC","short":"#FFFF00CC"}
            assert all(row["longUsd"]>=0 and row["shortUsd"]>=0 for row in profile["profileRows"])
            assert (profile.get("profileWindow") is not None)==tagged,(profile.get("profileWindow"),p.process("chart").package)
            if tagged:
                w=profile["profileWindow"]
                assert w=={"startMs":bars["time"][-LOOKBACK],"endMs":bars["closeTime"][-1],
                           "cutoffMs":None,"mode":"lookback_bars"},(w,bars["time"][-LOOKBACK],bars["closeTime"][-1])
            print("Actual scoped worker",{"tagged":tagged,"chart":cid,"revision":revision,"bars":N,
                "rows":len(profile["profileRows"]),"window":profile.get("profileWindow"),
                "modulePackage":p.process("chart").package,"modulePID":module["pid"]},flush=True)
    await wait_for(lambda:ws not in p.host.workspaces.native_chart_previews)
    return {"tagged":tagged,"bars":N,"rows":len(profile["profileRows"]),"window":profile.get("profileWindow")}

async def gui(p,ws,saved,cid,tagged,output):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image
    origin=f"http://127.0.0.1:{p.port}/";base=f"ws://127.0.0.1:{p.port}"
    proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_GUI_BINARY"],"--host",base+"/ws/bridge",
        "--origin",origin,"--open-snapshot",saved["snapshotId"],env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
    conn=None
    try:
        await wait_for(lambda:ws in p.host.workspaces.native_window_owners or proc.returncode is not None)
        assert proc.returncode is None
        owner=p.host.workspaces.native_window_owners[ws]
        await wait_for(lambda:owner.sequence>=2)
        conn=display.Display();root=conn.screen().root
        win=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        async def click(x,y):
            pt=root.translate_coords(win,x,y)
            xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.1)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.3)
        def capture():
            shape=win.get_geometry();image=win.get_image(0,0,shape.width,shape.height,X.ZPixmap,0xffffffff)
            out=Image.frombytes("RGB",(shape.width,shape.height),image.data,"raw","BGRX")
            assert out.size==(1180,760)
            return out
        def color_counts(image):
            # Check presence/retirement of the two deliberately distinctive
            # profile colors in the actual plot's right dock, not geometry math.
            magenta=yellow=0
            for r,g,b in image.crop((800,350,1080,705)).getdata():
                magenta+=int(r>95 and b>95 and g<min(r,b)*.45)
                yellow+=int(r>95 and g>95 and b<min(r,g)*.45)
            return magenta,yellow
        await click(120,252);await asyncio.sleep(2);await click(266,304)
        await wait_for(lambda:ws in p.host.workspaces.native_chart_previews or proc.returncode is not None)
        assert proc.returncode is None
        lease=p.host.workspaces.native_chart_previews[ws];assert lease.chart_id==cid and lease.module_valid()
        async with asyncio.timeout(25):
            while True:
                image=capture();counts=color_counts(image)
                if tagged and min(counts)>180:break
                if not tagged:
                    await asyncio.sleep(5);image=capture();counts=color_counts(image)
                    assert max(counts)<60,counts
                    break
                await asyncio.sleep(.3)
        assert not p.host.workspaces.sessions and p.host.workspaces.native_window_owners[ws] is owner
        image.save(output/("TalyxShell-Stage26-realized-profile-native.png" if tagged else "TalyxShell-Stage26-untagged-pending.png"))
        print("Actual native window profile colors",tagged,counts,flush=True)
        # Genuine ordinary Chart stream takes priority and retires old scene.
        async with websockets.connect(base+"/ws/bridge",origin=origin.rstrip("/")) as other:
            stamp=json.loads((await other.recv()).split(b"\n")[0])
            normal=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":ws})
            async with websockets.connect(normal) as socket:
                await socket.recv()
                await wait_for(lambda:lease.revoked.is_set() and ws not in p.host.workspaces.native_chart_previews)
                await asyncio.sleep(2)
                retired=color_counts(capture());assert max(retired)<60,retired
                print("Actual ordinary revocation; native profile retired",retired,flush=True)
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,propagate=False);conn.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        await wait_for(lambda:not p.host.workspaces.native_chart_previews and not p.host.workspaces.native_window_owners)
        return {"colors":counts,"retired":retired}
    finally:
        if conn:conn.close()
        if proc.returncode is None:proc.kill();await proc.wait()

async def run(reference,output,tagged,metadata_only):
    with tempfile.TemporaryDirectory(prefix="talyx-shell-realized-profile-") as directory:
        d=Path(directory);official=prepare(d/"modules",("market",))
        entry=official/"market/backend/entry.py";entry.write_text(source(entry.read_text()))
        if tagged:module=pinned_worker(reference,official)
        else:
            module=ROOT/"modules/chart"
            assert "profileWindow" not in (module/"backend/derivatives_parts/realized_liquidations.py").read_text()
            (official/"chart").symlink_to(module,target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            assert p.process("chart").directory.resolve()==module.resolve()
            ws=await p.workspace("Realized profile · synthetic ticks")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT:USDT","timeframe":"1m",
                "indicators":[{"name":"realized_liquidations","params":{"rangeMode":"lookback_bars","lookbackBars":LOOKBACK,
                    "rowCount":32,"dock":"right","long_color":"#FF00FFCC","short_color":"#FFFF00CC"}}]}},workspace=ws)
            cid,rev=chart["chartId"],chart["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
            state=window_state({"id":"chart","kind":"module:chart","state":{"panelType":"chart.main","state":{
                "version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},"revisions":{cid:rev},"opaque":[None,1]}}})
            saved=await p.host.workspaces.save({"name":"Realized profile · synthetic ticks","workspace":state},ws)
            path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            original=rows();assert len(original)==1
            evidence=await probe(p,ws,saved,cid,rev,tagged)
            if not metadata_only:evidence.update(await gui(p,ws,saved,cid,tagged,output))
            async with asyncio.timeout(15):
                while (await p.call("market.subscribers"))["liquidations"]:await asyncio.sleep(.1)
            assert rows()==original and path.read_bytes()==before and not p.host.workspaces.sessions
            evidence["rawSnapshotAndChartRowsUnchanged"]=True
            evidence["chartPin"]=PIN
            evidence["shellParent"]=PARENT
            evidence["commonBase"]=BASE
            evidence["profileSourceSHA256"]=hashlib.sha256((module/"backend/derivatives_parts/realized_liquidations.py").read_bytes()).hexdigest()
            evidence["wireSourceSHA256"]=hashlib.sha256((module/"backend/wire.py").read_bytes()).hexdigest()
            evidence["nativePreviewRouteSHA256"]=hashlib.sha256((module/"backend/routes.py").read_bytes()).hexdigest()
            evidence["derivativeSubscriptionsRetired"]=True
            evidence["worker"]="disposable source composition" if tagged else "original Shell worker"
            print("Actual profile integration proof",evidence,flush=True)
            if not metadata_only:
                (output/("tagged.json" if tagged else "untagged.json")).write_text(json.dumps(evidence,indent=2)+"\n")

async def main():
    a=argparse.ArgumentParser();a.add_argument("reference",type=Path);a.add_argument("output",type=Path);a.add_argument("--metadata-only",action="store_true")
    args=a.parse_args();args.output.mkdir(parents=True,exist_ok=True)
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_HOST")=="yes"
    for tagged in (False,True):await run(args.reference.resolve(),args.output.resolve(),tagged,args.metadata_only)
if __name__=="__main__":asyncio.run(main())

"""Actual original Quant worker + Host; native main Dock read-only preview.
Only fixture setup creates real synthetic research objects. The preview
never adopts, runs, reads code, invokes kernels, changes data or saves state.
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

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,window_state
from host.instance import HostInstance
from live_native_module_attention import words,until

def image(root):
    out={}
    for path in sorted(root.rglob("*")):
        if not path.is_file() or path.name.endswith(("-wal","-shm","-journal")):continue
        key=str(path.relative_to(root))
        if path.suffix in (".sqlite3",".sqlite",".db"):
            with closing(sqlite3.connect(path.as_uri()+"?mode=ro",uri=True)) as db:
                db.execute("PRAGMA query_only=ON")
                out[key]=tuple(db.iterdump())
        else:out[key]=hashlib.sha256(path.read_bytes()).hexdigest()
    return out

def layout(object_id,unsupported=False):
    state={"objectId":object_id,"view":"work","side":"none"}
    if unsupported:state["runId"]="synthetic-unavailable"
    value=window_state({"id":"quant-panel","kind":"module:quant","state":{"panelType":"quant.workspace","state":state}})
    value["layout"]["panels"]["quant-panel"]["title"]="Quant"
    return value

async def seed(p):
    ws=await p.workspace("Quant fixture")
    s=await p.call("quant.create_object",{"kind":"signal","name":"Fixture Momentum"},workspace=ws)
    s=await p.call("quant.update_object",{"objectId":s["objectId"],"expectedVersion":s["version"],"name":"Fixture Momentum v2"},workspace=ws)
    strategy=await p.call("quant.create_object",{"kind":"strategy","preset":"strategy_ma_cross","name":"Fixture Crossover"},workspace=ws)
    foreign_ws=await p.workspace("Other isolated fixture")
    foreign=await p.call("quant.create_object",{"kind":"signal","name":"Foreign fixture"},workspace=foreign_ws)
    saved=await p.host.workspaces.save({"name":"Quant saved workspace","workspace":layout(s["objectId"])},ws)
    missing_ws=await p.workspace("Foreign reference fixture")
    missing=await p.host.workspaces.save({"name":"Foreign reference workspace","workspace":layout(foreign["objectId"])},missing_ws)
    unsupported_ws=await p.workspace("Unsupported Quant fixture")
    unsupported=await p.host.workspaces.save({"name":"Unsupported workspace","workspace":layout(foreign["objectId"],True)},unsupported_ws)
    return {"ws":ws,"selected":s,"other":strategy,"foreign":foreign,"saved":saved,"missing":missing,"unsupported":unsupported}

async def check_original(p,record):
    ws=record["ws"];selected=record["selected"];other=record["other"]
    rows=await p.call("quant.list_objects",{"scope":"workspace","limit":40},workspace=ws)
    assert rows["total"]==2 and {v["objectId"] for v in rows["items"]}=={selected["objectId"],other["objectId"]}
    assert all(v["workspaceId"]==ws for v in rows["items"])
    summary=await p.call("quant.read_object",{"objectId":selected["objectId"],"part":"summary"},workspace=ws)
    assert summary["name"]=="Fixture Momentum v2" and summary["version"]==2 and summary["workspaceId"]==ws
    assert len(summary["projectDigest"])==64
    runs=await p.call("quant.list_runs",{"objectId":selected["objectId"],"scope":"workspace","limit":40},workspace=ws)
    assert runs["items"]==[] and runs["total"]==0
    return {"rows":rows,"summary":summary,"runs":runs}

async def gui(p,record,output,mode):
    from PIL import Image
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    saved=record["saved" if mode in ("first","reopen") else mode]
    conn=display.Display();screen=conn.screen().root;proc=None
    # Observe the real, unmodified Host router call as received, not a fake
    # responder. Only synthetic fixture IDs/bodies are recorded.
    observed=[]
    original=p.host.router.receive
    def observe(endpoint,envelope,body):
        cap=envelope.get("cap","")
        if envelope.get("t")=="call" and cap.startswith("quant.") and str(envelope.get("id","")).startswith("native-"):
            observed.append((cap,envelope.get("ws"),json.loads(body)))
        return original(endpoint,envelope,body)
    p.host.router.receive=observe
    try:
        # A prior XTEST click leaves the pointer on the old row. Move outside
        # the new window before mapping so its hover outline does not obscure
        # the OCR locator. The actual local-selection click remains physical.
        xtest.fake_input(conn,X.MotionNotify,x=1300,y=850);conn.sync()
        proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_SHELL_BINARY"],
            "--host",f"ws://127.0.0.1:{p.port}/ws/bridge","--origin",f"http://127.0.0.1:{p.port}/",
            "--open-snapshot",saved["snapshotId"],"--disposable-quant-preview",
            stdin=asyncio.subprocess.DEVNULL,stdout=asyncio.subprocess.PIPE,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
        win=await until(lambda:next((w for w in screen.query_tree().children if "Native Shell Preview" in (w.get_wm_name() or "")
                       and w.get_attributes().map_state==X.IsViewable),None))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        def capture():
            geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
            return Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
        async def has(word,box=(0,130,1180,700)):
            try:
                async with asyncio.timeout(35):
                    while True:
                        rows=await asyncio.to_thread(words,capture(),box)
                        match=next((v for v in rows if v["text"].lower().rstrip(".,:;")==word.lower()),None)
                        if match:return match
                        await asyncio.sleep(.2)
            except TimeoutError:
                capture().save(output/f"locator-{mode}-{word}.png");raise
        async def click(word,box):
            v=await has(word,box)
            point=screen.translate_coords(win,round(v["x"]+v["w"]/2),round(v["y"]+v["h"]/2))
            xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
            xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.08)
            xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.25)
        if mode in ("first","reopen"):
            await has("Momentum");await has("Crossover",(20,310,320,350));await has("Verified",(590,130,1180,700));await has("runs",(590,130,1180,700))
            assert not p.host.workspaces.native_window_owners and not p.host.workspaces.native_chart_previews
            capture().save(output/f"{mode}-saved-selection.png")
            if mode=="first":
                await click("Crossover",(20,310,320,350));await has("unchanged",(590,130,1180,700))
                capture().save(output/"first-local-selection.png")
        elif mode=="missing":
            await has("absent");await has("adoption")
            # No fabricated foreign object; the list-before-read gate refused.
            capture().save(output/"foreign-scope-refused.png")
        else:
            await has("Unsupported");await has("adoption")
            capture().save(output/"unsupported-route-refused.png")
        expected=[]
        ws=record["ws"]
        if mode in ("first","reopen"):
            selected=record["selected"]["objectId"]
            expected=[
                ("quant.list_objects",ws,{"scope":"workspace","limit":40}),
                ("quant.read_object",ws,{"objectId":selected,"part":"summary"}),
                ("quant.list_runs",ws,{"objectId":selected,"scope":"workspace","limit":40}),
                ("quant.read_object",ws,{"objectId":selected,"part":"summary"}),
            ]
        elif mode=="missing":
            expected=[("quant.list_objects",saved["workspaceId"],{"scope":"workspace","limit":40})]
        assert observed==expected,(mode,observed,expected)
        (output/f"{mode}-router-calls.json").write_text(json.dumps(observed,indent=2))
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,event_mask=0);conn.sync()
        assert await asyncio.wait_for(proc.wait(),15)==0
        print("PASS actual native main Quant Dock",mode,flush=True)
    finally:
        p.host.router.receive=original
        if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_QUANT")=="yes"
    protocol="--protocol-only" in sys.argv
    output=None if protocol else Path(sys.argv[1])
    if output:output.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="talyx-native-quant-preview-") as name:
        root=Path(name);modules=prepare(root/"modules",("market",))
        (modules/"quant").symlink_to(ROOT/"modules/quant",target_is_directory=True)
        lock=HostInstance(root/"data");lock.acquire({"fixture":"quant-read-only"})
        try:
            async with running(root,official_root=modules,wait=("market","quant")) as p:
                record=await seed(p);proof=await check_original(p,record)
                quant=root/"data/modules/quant"
                before=image(quant)
                snapshots={k:p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes() for k in ("saved","missing","unsupported")}
                if not protocol:
                    for mode in ("first","missing","unsupported"):await gui(p,record,output,mode)
                assert image(quant)==before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                print("PASS actual original Quant objects and selected persisted summary",proof["summary"]["name"],proof["summary"]["version"],flush=True)
        finally:lock.close()
        # Reopen original Host and real worker, no reseed/adopt.
        lock=HostInstance(root/"data");lock.acquire({"fixture":"quant-read-only-reopen"})
        try:
            async with running(root,official_root=modules,wait=("market","quant")) as p:
                current=await check_original(p,record)
                assert current==proof
                if not protocol:await gui(p,record,output,"reopen")
                assert image(quant)==before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                print("PASS actual original Quant reopen exact selected object/project digest/runs and stored data",flush=True)
        finally:lock.close()
        if output:
            (output/"proof.json").write_text(json.dumps({"selected":proof["summary"],"objects":proof["rows"]["items"],"runs":proof["runs"],
                "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in output.glob("*.png")}},indent=2))
if __name__=="__main__":asyncio.run(main())

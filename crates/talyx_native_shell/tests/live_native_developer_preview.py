"""Actual original Developer worker/Host saved-reference metadata, no file access.

Synthetic project setup uses original project.open; saved sources are real
fixture file references in Host v6 state, NOT opened document buffers.
Original Developer registry is global; unknown and registered references
yield the same snapshot-only projection, not an existence/name oracle.
"""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,window_state
from host.instance import HostInstance
from talyx_sdk import ContractError
from live_native_quant_preview import image
from live_native_module_attention import words,until

AUDIT='''import sys,os,ipaddress
from pathlib import Path
audit_file=Path(os.environ["TALYX_STAGE46_AUDIT"])
project_root=os.environ["TALYX_STAGE46_PROJECT_ROOT"]
with audit_file.open("a") as f:f.write(f"ready {os.getpid()}\\n")
def local(host):
    if host in (None,"localhost","127.0.0.1","::1",b"localhost",b"127.0.0.1",b"::1"):return True
    try:return ipaddress.ip_address(host).is_loopback
    except ValueError:return False
def audit(event,args):
    target=None
    if event=="socket.connect" and isinstance(args[1],tuple):target=args[1][0]
    elif event=="socket.getaddrinfo":target=args[0]
    if target is not None and not local(target):
        with audit_file.open("a") as f:f.write(f"blocked network {os.getpid()} {target}\\n")
        raise PermissionError("Fixture forbids non-loopback network")
    if event=="open" and isinstance(args[0],(str,bytes)):
        path=os.fsdecode(args[0])
        if path==project_root or path.startswith(project_root+os.sep):
            with audit_file.open("a") as f:f.write(f"blocked project open {os.getpid()}\\n")
            raise PermissionError("Metadata fixture may not open project files")
sys.addaudithook(audit)
'''
KEYS={"workspaceId","snapshotId","revision","panelId","projectReference","documentReferences","activeDocumentIndex","referenceOnly"}

def layout(project_id,project_root,unsupported=False):
    sources=[{"kind":"file","uri":p.as_uri(),"projectId":project_id} for p in (project_root/"first.txt",project_root/"second.txt")]
    state={"view":"editor","activeProjectId":project_id,"sources":sources,"activeSource":sources[1],"treeWidth":240}
    if unsupported:state["checkpoint"]={"unsupported":"never restored"}
    value=window_state({"id":"developer-panel","kind":"module:developer","state":{"panelType":"developer.main","state":state}})
    value["layout"]["panels"]["developer-panel"]["title"]="Developer"
    return value

async def seed(p,root):
    ws=await p.workspace("Developer fixture")
    project=await p.call("developer.projects.open",{"directory":str(root),"name":"Fixture private project name"},workspace=ws)
    registered=project["projectId"]
    saved=await p.host.workspaces.save({"name":"Saved Developer references","workspace":layout(registered,root)},ws)
    unknown_ws=await p.workspace("Unregistered reference")
    unknown=await p.host.workspaces.save({"name":"Unknown Developer reference","workspace":layout("unknown-synthetic-id",root)},unknown_ws)
    copied_ws=await p.workspace("Copied registered reference")
    copied=await p.host.workspaces.save({"name":"Copied Developer reference","workspace":layout(registered,root)},copied_ws)
    bad_ws=await p.workspace("Unsupported reference")
    bad=await p.host.workspaces.save({"name":"Unsupported Developer reference","workspace":layout(registered,root,True)},bad_ws)
    return dict(registered=registered,saved=saved,unknown=unknown,copied=copied,unsupported=bad)

def request(saved):
    return {"snapshotId":saved["snapshotId"],"revision":saved["revision"],"panelId":"developer-panel"}

async def check_original(p,record,audit):
    contract=json.loads((ROOT/"modules/developer/public/contract.json").read_text())
    spec=contract["actions"]["projects.saved_metadata"]
    assert spec["effects"]==["read"] and spec["task"] is False and spec["callers"]==["user"]
    results={}
    for key in ("saved","unknown","copied"):
        saved=record[key]
        result=await p.call("developer.projects.saved_metadata",request(saved),workspace=saved["workspaceId"])
        assert set(result)==KEYS and all(result[k]==saved[k] for k in ("workspaceId","snapshotId","revision"))
        assert result["projectReference"]==("unknown-synthetic-id" if key=="unknown" else record["registered"])
        assert result["documentReferences"]==2 and result["activeDocumentIndex"]==1 and result["referenceOnly"] is True
        assert "Fixture private" not in json.dumps(result) and "file:" not in json.dumps(result)
        results[key]=result
    # Same metadata shape before/after exact authorized reference only;
    # unknown registry membership cannot leak via availability/name.
    semantic=lambda v:{k:v[k] for k in ("documentReferences","activeDocumentIndex","referenceOnly")}
    assert semantic(results["saved"])==semantic(results["unknown"])==semantic(results["copied"])
    saved=record["saved"];bad=record["unsupported"]
    for ws,body in ((record["unknown"]["workspaceId"],request(saved)),
                    (saved["workspaceId"],{**request(saved),"revision":"0"*64}),
                    (saved["workspaceId"],{**request(saved),"panelId":"foreign-panel"}),
                    (saved["workspaceId"],{**request(saved),"projectId":record["registered"]}),
                    (bad["workspaceId"],request(bad))):
        try:await p.call("developer.projects.saved_metadata",body,workspace=ws)
        except ContractError:pass
        else:raise AssertionError("Wrong scope/revision/panel/project/checkpoint admitted")
    pid=p.process("developer").process.pid
    assert f"ready {pid}" in audit.read_text().splitlines(),(pid,audit.read_text())
    assert "blocked " not in audit.read_text()
    return results

async def gui(p,record,output,mode):
    from PIL import Image
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    saved=record["saved" if mode in ("first","reopen") else mode]
    conn=display.Display();screen=conn.screen().root;proc=None
    observed=[];original=p.host.router.receive
    def observe(endpoint,envelope,body):
        cap=envelope.get("cap","")
        if envelope.get("t")=="call" and cap.startswith("developer.") and str(envelope.get("id","")).startswith("native-"):
            observed.append((cap,envelope.get("ws"),json.loads(body)))
        return original(endpoint,envelope,body)
    p.host.router.receive=observe
    try:
        xtest.fake_input(conn,X.MotionNotify,x=1300,y=850);conn.sync()
        proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_SHELL_BINARY"],
            "--host",f"ws://127.0.0.1:{p.port}/ws/bridge","--origin",f"http://127.0.0.1:{p.port}/",
            "--open-snapshot",saved["snapshotId"],"--disposable-developer-preview",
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
        if mode=="unsupported":
            await has("Unsupported");await has("checkpoint")
            expected=[]
        else:
            await has("unverified");await has("references");await has("selected")
            assert not p.host.workspaces.native_window_owners and not p.host.workspaces.native_chart_previews
            expected=[("developer.projects.saved_metadata",saved["workspaceId"],request(saved))]
        capture().save(output/f"{mode}-developer-metadata.png")
        assert observed==expected,(mode,observed,expected)
        (output/f"{mode}-router-calls.json").write_text(json.dumps(observed,indent=2))
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,event_mask=0);conn.sync()
        assert await asyncio.wait_for(proc.wait(),15)==0
        print("PASS actual native main Developer saved-reference Dock",mode,flush=True)
    finally:
        p.host.router.receive=original
        if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_DEVELOPER")=="yes"
    protocol="--protocol-only" in sys.argv
    output=None if protocol else Path(sys.argv[1])
    if output:output.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="talyx-native-developer-preview-") as name:
        root=Path(name);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/developer",modules/"developer",ignore=shutil.ignore_patterns("__pycache__"))
        (modules/"sitecustomize.py").write_text(AUDIT)
        project=root/"fixture-project";project.mkdir()
        (project/"first.txt").touch();(project/"second.txt").touch()
        audit=root/"worker-audit.log"
        os.environ["TALYX_STAGE46_AUDIT"]=str(audit)
        os.environ["TALYX_STAGE46_PROJECT_ROOT"]=str(project)
        data=root/"data/modules/developer"
        lock=HostInstance(root/"data");lock.acquire({"fixture":"developer-saved-metadata-ref-only"})
        try:
            async with running(root,official_root=modules,wait=("developer",)) as p:
                record=await seed(p,project)
                before=image(data);sources_before=image(project)
                snapshots={k:p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes() for k in ("saved","unknown","copied","unsupported")}
                proof=await check_original(p,record,audit)
                if not protocol:
                    for mode in ("first","unknown","copied","unsupported"):await gui(p,record,output,mode)
                assert image(data)==before and image(project)==sources_before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                assert "blocked " not in audit.read_text()
                print("PASS original Developer exact saved reference metadata; no global registry existence/name leak, wrong scope refused, no project file open",flush=True)
        finally:lock.close()
        lock=HostInstance(root/"data");lock.acquire({"fixture":"developer-saved-metadata-reopen"})
        try:
            async with running(root,official_root=modules,wait=("developer",)) as p:
                assert await check_original(p,record,audit)==proof
                if not protocol:await gui(p,record,output,"reopen")
                assert image(data)==before and image(project)==sources_before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                assert "blocked " not in audit.read_text()
                print("PASS original Developer reopen same saved refs, exact project/data/snapshots and no project file/network access",flush=True)
        finally:lock.close()
        if output:
            (output/"proof.json").write_text(json.dumps({"metadata":proof,"workerAudit":audit.read_text(),
                "routerCalls":{p.stem:json.loads(p.read_text()) for p in output.glob("*router-calls.json")},
                "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in output.glob("*.png")}},indent=2))
if __name__=="__main__":asyncio.run(main())

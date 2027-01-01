"""Actual original Host and official Agent module, metadata-only main Dock.

Explicit disposable fixture. A fresh, synthetic exchange-rate cache avoids
startup download; a process-local Python audit hook refuses non-loopback
network connections/DNS and records any unexpected attempt. No model,
provider, bot, task or conversation message is invoked.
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
import time

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,window_state
from host.instance import HostInstance
from talyx_sdk import ContractError
from live_native_quant_preview import image
from live_native_module_attention import words,until

# Copy official module's exact files into disposable module root so the
# worker really loads this sibling audit hook via original supervisor's
# module import path. The official module's source is not patched.
AUDIT='''import sys,os,ipaddress
from pathlib import Path
path=Path(os.environ["TALYX_STAGE45_AUDIT"])
with path.open("a") as f:f.write(f"ready {os.getpid()}\\n")
def local(host):
    if host in (None,"localhost","127.0.0.1","::1",b"localhost",b"127.0.0.1",b"::1"):return True
    try:return ipaddress.ip_address(host).is_loopback
    except ValueError:return False
def audit(event,args):
    target=None
    if event=="socket.connect" and isinstance(args[1],tuple):target=args[1][0]
    elif event=="socket.getaddrinfo":target=args[0]
    if target is not None and not local(target):
        with path.open("a") as f:f.write(f"blocked {os.getpid()} {target}\\n")
        raise PermissionError("Disposable Agent fixture forbids non-loopback network")
sys.addaudithook(audit)
'''
METADATA={"id","workspaceId","title","kind","pinned","archived","updatedAt"}

def layout(conversation_id,unsupported=False):
    state={"mode":"bots" if unsupported else "chats","conversationId":conversation_id}
    value=window_state({"id":"agent-panel","kind":"module:agent","state":{"panelType":"agent.chat","state":state}})
    value["layout"]["panels"]["agent-panel"]["title"]="Agent"
    return value

async def chat(p,ws,op,**args):
    return await p.call("agent.chat",{"operation":{"op":op,**args}},workspace=ws)

async def seed(p):
    ws=await p.workspace("Agent fixture")
    first=(await chat(p,ws,"create",title="Fixture Research"))["result"]
    first=(await chat(p,ws,"update",conversationId=first["id"],changes={"pinned":True}))["result"]
    second=(await chat(p,ws,"create",title="Fixture Review"))["result"]
    second=(await chat(p,ws,"update",conversationId=second["id"],changes={"archived":True}))["result"]
    foreign_ws=await p.workspace("Other synthetic workspace")
    foreign=(await chat(p,foreign_ws,"create",title="Foreign synthetic conversation"))["result"]
    saved=await p.host.workspaces.save({"name":"Agent saved workspace","workspace":layout(first["id"])},ws)
    missing_ws=await p.workspace("Foreign reference")
    missing=await p.host.workspaces.save({"name":"Foreign Agent reference","workspace":layout(foreign["id"])},missing_ws)
    unsupported_ws=await p.workspace("Unsupported Agent route")
    unsupported=await p.host.workspaces.save({"name":"Unsupported Agent route","workspace":layout(foreign["id"],True)},unsupported_ws)
    many_ws=await p.workspace("Incomplete inventory")
    many=[(await chat(p,many_ws,"create",title=f"Fixture record {i:02}"))["result"] for i in range(26)]
    truncated=await p.host.workspaces.save({"name":"Truncated Agent inventory","workspace":layout(many[0]["id"])},many_ws)
    return dict(ws=ws,first=first,second=second,foreign=foreign,saved=saved,missing=missing,unsupported=unsupported,truncated=truncated,many_ws=many_ws)

async def check_original(p,record,audit):
    contract=json.loads((ROOT/"modules/agent/public/contract.json").read_text())
    spec=contract["actions"]["chat"]
    assert spec["task"] is False and spec["effectBranches"]["path"]=="operation.op"
    assert spec["effectBranches"]["branches"]["list_metadata"]=={"effects":["read"]}
    assert spec["effectBranches"]["branches"]["create"]=={"effects":["write"]}
    ws=record["ws"]
    value=await chat(p,ws,"list_metadata",offset=0)
    assert set(value)=={"result"} and set(value["result"])=={"items","nextOffset"} and value["result"]["nextOffset"] is None
    rows=value["result"]["items"]
    assert len(rows)==2 and all(set(r)==METADATA and r["workspaceId"]==ws and r["kind"]=="chat" for r in rows)
    assert {r["id"] for r in rows}=={record["first"]["id"],record["second"]["id"]}
    assert rows[0]["title"]=="Fixture Research" and rows[0]["pinned"] is True
    assert rows[1]["title"]=="Fixture Review" and rows[1]["archived"] is True
    assert (await chat(p,record["missing"]["workspaceId"],"list_metadata"))=={"result":{"items":[],"nextOffset":None}}
    many=await chat(p,record["many_ws"],"list_metadata")
    assert len(many["result"]["items"])==25 and many["result"]["nextOffset"]==25 and set(many)=={"result"}
    tail=await chat(p,record["many_ws"],"list_metadata",offset=25)
    assert len(tail["result"]["items"])==1 and tail["result"]["nextOffset"] is None
    for scope,args in [(None,{}),(ws,{"conversationId":record["foreign"]["id"]})]:
        try:await chat(p,scope,"list_metadata",**args)
        except ContractError:pass
        else:raise AssertionError("Invalid metadata read was accepted")
    pid=p.process("agent").process.pid
    assert f"ready {pid}" in audit.read_text().splitlines(),(pid,audit.read_text())
    assert "blocked " not in audit.read_text()
    return value

async def gui(p,record,output,mode):
    from PIL import Image
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    saved=record["saved" if mode in ("first","reopen") else mode]
    conn=display.Display();screen=conn.screen().root;proc=None
    observed=[];original=p.host.router.receive
    def observe(endpoint,envelope,body):
        cap=envelope.get("cap","")
        if envelope.get("t")=="call" and cap.startswith("agent.") and str(envelope.get("id","")).startswith("native-"):
            observed.append((cap,envelope.get("ws"),json.loads(body)))
        return original(endpoint,envelope,body)
    p.host.router.receive=observe
    try:
        xtest.fake_input(conn,X.MotionNotify,x=1300,y=850);conn.sync()
        proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_SHELL_BINARY"],
            "--host",f"ws://127.0.0.1:{p.port}/ws/bridge","--origin",f"http://127.0.0.1:{p.port}/",
            "--open-snapshot",saved["snapshotId"],"--disposable-agent-preview",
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
            await has("Research",(20,305,320,360));await has("Review",(20,360,320,430))
            await has("Pinned",(590,305,1180,600));await has("messages",(590,305,1180,600))
            assert not p.host.workspaces.native_window_owners and not p.host.workspaces.native_chart_previews
            capture().save(output/f"{mode}-saved-selection.png")
            if mode=="first":
                await click("Review",(20,360,320,430));await has("unchanged",(590,305,1180,600))
                capture().save(output/"first-local-selection.png")
        elif mode=="missing":
            await has("absent");await has("adoption");capture().save(output/"foreign-scope-refused.png")
        elif mode=="unsupported":
            await has("Unsupported");await has("bots");capture().save(output/"unsupported-route-refused.png")
        else:
            await has("bounded");await has("inventory");capture().save(output/"truncated-inventory-refused.png")
        expected=[] if mode=="unsupported" else [
            ("agent.chat",saved["workspaceId"],{"operation":{"op":"list_metadata","offset":0}})]
        assert observed==expected,(mode,observed,expected)
        (output/f"{mode}-router-calls.json").write_text(json.dumps(observed,indent=2))
        event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
            data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        win.send_event(event,event_mask=0);conn.sync()
        assert await asyncio.wait_for(proc.wait(),15)==0
        print("PASS actual native main Agent metadata Dock",mode,flush=True)
    finally:
        p.host.router.receive=original
        if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    protocol="--protocol-only" in sys.argv
    output=None if protocol else Path(sys.argv[1])
    if output:output.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(prefix="talyx-native-agent-preview-") as name:
        root=Path(name);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        (modules/"sitecustomize.py").write_text(AUDIT)
        audit=root/"worker-network-audit.log"
        os.environ["TALYX_STAGE45_AUDIT"]=str(audit)
        agent=root/"data/modules/agent";agent.mkdir(parents=True)
        (agent/"exchange_rates.json").write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
        lock=HostInstance(root/"data");lock.acquire({"fixture":"agent-metadata-only"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                record=await seed(p);proof=await check_original(p,record,audit)
                before=image(agent)
                snapshots={k:p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes() for k in ("saved","missing","unsupported","truncated")}
                if not protocol:
                    for mode in ("first","missing","unsupported","truncated"):await gui(p,record,output,mode)
                assert image(agent)==before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                assert "blocked " not in audit.read_text()
                print("PASS original Agent exact inline metadata, 25+1 pagination, no scope leak or content",flush=True)
        finally:lock.close()
        lock=HostInstance(root/"data");lock.acquire({"fixture":"agent-metadata-reopen"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                assert await check_original(p,record,audit)==proof
                if not protocol:await gui(p,record,output,"reopen")
                assert image(agent)==before
                assert all(p.host.workspaces._snapshot_path(record[k]["snapshotId"]).read_bytes()==v for k,v in snapshots.items())
                assert "blocked " not in audit.read_text()
                print("PASS original Agent reopened exact metadata, stored rows/files/snapshots and no non-loopback network",flush=True)
        finally:lock.close()
        if output:
            (output/"proof.json").write_text(json.dumps({"metadata":proof,"networkAudit":audit.read_text(),
                "routerCalls":{p.stem:json.loads(p.read_text()) for p in output.glob("*router-calls.json")},
                "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in output.glob("*.png")}},indent=2))
if __name__=="__main__":asyncio.run(main())

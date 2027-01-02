"""Disposable actual original Host + official Agent worker + Rust native Agent pane.
No provider, tool, routine or external endpoint runs. A no-model send is an
intentional original refusal. The bridge uses the real window session and
Host's exact private-route forwarding rather than inventing a new authority.
"""
from __future__ import annotations
import asyncio
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
from collections import deque

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT), str(ROOT / "sdk")]
import httpx
import websockets
from tests.platform.harness import prepare, running
from host.instance import HostInstance

AUDIT = '''import sys,os,ipaddress
from pathlib import Path
path=Path(os.environ["TALYX_AGENT_NATIVE_AUDIT"])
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


async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT") == "yes"
    binary = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
    assert binary.is_file()
    with tempfile.TemporaryDirectory(prefix="talyx-agent-native-fixture-") as td:
        root = Path(td)
        modules = prepare(root / "modules", ())
        shutil.copytree(ROOT / "modules/agent", modules / "agent", ignore=shutil.ignore_patterns("__pycache__"))
        (modules / "sitecustomize.py").write_text(AUDIT)
        audit = root / "worker-network-audit.log"
        os.environ["TALYX_AGENT_NATIVE_AUDIT"] = str(audit)
        store = root / "data/modules/agent"
        store.mkdir(parents=True)
        (store / "exchange_rates.json").write_text(json.dumps({"date": "synthetic-offline", "fetchedAt": time.time(), "perEuro": {"EUR": "1"}}))
        lock = HostInstance(root / "data")
        lock.acquire({"fixture": "agent-native-functional"})
        proof = {}
        try:
            async with running(root, official_root=modules, wait=("agent",)) as p:
                ws = await p.workspace("Disposable native Agent")
                foreign = await p.workspace("Disposable separate workspace")
                base = f"http://127.0.0.1:{p.port}"
                scope = {"workspaceId": ws, "panelId": "native-agent", "generation": 1}
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge", proxy=None, origin=base, max_size=None) as bridge:
                    header = json.loads((await bridge.recv()).partition(b"\n")[0])
                    assert header["t"] == "welcome"
                    session = header["session"]
                    async with httpx.AsyncClient(base_url=base, trust_env=False, timeout=30) as client:
                        async def route(which, op, value, workplace=ws, *, refused=False):
                            response = await client.post(f"/m/agent/{which}", headers={"x-talyx-session": session, "x-talyx-workspace": workplace},
                                                         json={"operation":op,"value":value})
                            data = response.json()
                            if refused:
                                assert not response.is_success, (response.status_code,data)
                            else:
                                assert response.is_success, (response.status_code,data)
                            return data
                        unauth = await client.post("/m/agent/conversation", json={"operation":"list","value":{"offset":0}})
                        assert unauth.status_code == 403
                        foreign_chat = (await route("conversation","create",{},foreign))["id"]
                        first = (await route("conversation","create",{"title":"Fixture initial chat"}))["id"]
                        for i in range(25):
                            await route("conversation","create",{"title":f"Fixture {i:02d}"})
                        bot = (await route("bots","create",{"name":"Fixture idle bot","duty":""}))["id"]
                        rejected = await route("conversation","read",{"conversationId":foreign_chat},refused=True)
                        assert rejected["error"]["code"] != ""
                        # Subscribe to the original provider event before starting
                        # the pane, same lost-event recovery semantics as original.
                        await bridge.send(json.dumps({"t":"sub","id":"event-open","sub":"agent-event","cap":"agent.conversation_changed","ws":ws}).encode()+b"\n{}")
                        opened=json.loads((await bridge.recv()).partition(b"\n")[0])
                        assert opened["t"]=="result" and opened["id"]=="event-open", opened
                        driver = await asyncio.create_subprocess_exec(str(binary),stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE)
                        observed=[]
                        refused=[]
                        async def command(command):
                            driver.stdin.write(json.dumps(command).encode()+b"\n");await driver.stdin.drain()
                            line=await asyncio.wait_for(driver.stdout.readline(),20)
                            assert line, "native driver exited"
                            return json.loads(line)
                        async def pump(op, *, expected_refusal=False):
                            state=await command(op)
                            queue=deque(state["requests"])
                            seen=0
                            while queue:
                                seen+=1
                                assert seen<200, "native request loop"
                                req=queue.popleft()
                                assert req["scope"]==scope,req
                                payload={"operation":req["operation"],"value":req["value"]}
                                response=await client.post("/m/agent/"+req["route"],headers={"x-talyx-session":session,"x-talyx-workspace":ws},
                                                           json=payload)
                                observed.append((req["route"],req["operation"],response.status_code))
                                body=response.json()
                                result={"Ok":body} if response.is_success else {"Err":body.get("error",body)}
                                if not response.is_success:
                                    refused.append(body["error"]["code"])
                                    assert expected_refusal and req["operation"]=="send", (req,body)
                                state=await command({"op":"accept","response":{"id":req["id"],"scope":scope,"result":result}})
                                if not response.is_success:
                                    assert state["error"]
                                else:
                                    assert state["error"] is None, (req,state["error"])
                                queue.extend(state["requests"])
                            return state
                        try:
                            s=await pump({"op":"mount","scope":scope,"state":{"mode":"chats","objectId":first,"opaque":{"future":1}}})
                            assert len(s["conversations"])==26 and s["selected"]==first and s["snapshot"]["conversation"]["id"]==first
                            assert s["state"]["opaque"]=={"future":1}
                            assert foreign_chat not in {r["id"] for r in s["conversations"]}
                            assert sum(1 for r,o,_ in observed if r=="conversation" and o=="list")==2
                            frame=await pump({"op":"frame"})
                            assert frame["shapes"]>15
                            s=await pump({"op":"rename","title":"Renamed by native Agent"})
                            assert s["snapshot"]["conversation"]["title"]=="Renamed by native Agent"
                            s=await pump({"op":"pinned","value":True})
                            assert s["snapshot"]["conversation"]["pinned"] is True
                            old_water=s["snapshot"]["watermark"]
                            await route("conversation","update",{"conversationId":first,"changes":{"title":"Original route changed"}})
                            while True:
                                h,_,body=(await asyncio.wait_for(bridge.recv(),20)).partition(b"\n")
                                h=json.loads(h)
                                if h.get("t")!="item" or h.get("sub")!="agent-event":
                                    continue
                                e=json.loads(body)
                                if e["conversationId"]==first and e["seq"]>old_water:
                                    break
                            s=await pump({"op":"event","scope":scope,"event":"conversation","workspaceId":e["workspaceId"],"conversationId":e["conversationId"]})
                            assert s["snapshot"]["conversation"]["title"]=="Original route changed"
                            assert s["snapshot"]["watermark"]>=e["seq"]
                            before=s["snapshot"]["watermark"]
                            s=await pump({"op":"send","text":"No model must refuse (offline)"},expected_refusal=True)
                            assert refused==["model_missing"] and s["snapshot"]["watermark"]==before and not s["snapshot"]["cards"]
                            s=await pump({"op":"archived","value":True})
                            assert s["selected"] is None and next(r for r in s["conversations"] if r["id"]==first)["archived"]
                            s=await pump({"op":"create"})
                            created=s["selected"]
                            assert created and created!=first and len(s["conversations"])==27
                            actual=await route("conversation","read",{"conversationId":created})
                            assert actual["conversation"]["workspaceId"]==ws
                            s=await pump({"op":"mode","mode":"bots"})
                            assert [b["id"] for b in s["bots"]["bots"]]==[bot]
                            s=await pump({"op":"selectBot","id":bot})
                            assert s["botThread"]["id"]==bot and s["botThread"]["blocks"]
                            bot_frame=await pump({"op":"frame"})
                            assert bot_frame["shapes"]>15
                            # Real management: only synthetic idle bots, no model, no actual execution.
                            s=await pump({"op":"botCreate","name":"Native second bot","duty":""})
                            other_bot=s["selectedBot"]
                            assert other_bot and other_bot!=bot
                            s=await pump({"op":"botRename","name":"Renamed native bot"})
                            assert next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["name"]=="Renamed native bot"
                            s=await pump({"op":"botDuty","duty":"Offline fixture, do not execute"})
                            assert next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["duty"]=="Offline fixture, do not execute"
                            s=await pump({"op":"botPin","value":True})
                            assert next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["pinned"]
                            s=await pump({"op":"botHide","value":True})
                            assert next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["hidden"]
                            s=await pump({"op":"botHide","value":False})
                            assert not next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["hidden"]
                            # No model; existing original route rejects and sends nothing.
                            bot_before=s["botThread"]
                            s=await pump({"op":"botSend","text":"Offline no model refusal"},expected_refusal=True)
                            assert refused==["model_missing","model_missing"] and s["botThread"]==bot_before
                            # Inactive at creation; next enabled occurrence far in future, then pause/delete.
                            # Original scheduler owns recurrence; no test run and no external provider.
                            s=await pump({"op":"botSchedule","spec":{"name":"Fixture inactive schedule","instruction":"No model or external work",
                                "when":"Annually on December 31 UTC","rrule":"FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=31;BYHOUR=23;BYMINUTE=59","zone":"UTC","active":False}})
                            r=next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["routines"]
                            assert len(r)==1 and not r[0]["active"]
                            routine=r[0]["id"]
                            s=await pump({"op":"routineEdit","id":routine,"name":"Renamed fixture routine","instruction":"Offline no-op"})
                            r=next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["routines"][0]
                            assert r["name"]=="Renamed fixture routine" and r["instruction"]=="Offline no-op"
                            s=await pump({"op":"routineToggle","id":routine,"active":True})
                            assert next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["routines"][0]["active"]
                            s=await pump({"op":"routineToggle","id":routine,"active":False})
                            assert not next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["routines"][0]["active"]
                            s=await pump({"op":"routineDelete","id":routine})
                            assert not next(b for b in s["bots"]["bots"] if b["id"]==other_bot)["routines"]
                            s=await pump({"op":"groupCreate","members":[bot,other_bot]})
                            group=s["selectedBot"]
                            assert group and set(next(g for g in s["bots"]["groups"] if g["id"]==group)["members"])=={bot,other_bot}
                            s=await pump({"op":"botRename","name":"Native fixture group"})
                            assert next(g for g in s["bots"]["groups"] if g["id"]==group)["name"]=="Native fixture group"
                            s=await pump({"op":"botDelete"})
                            assert s["selectedBot"] is None and not s["bots"]["groups"]
                            s=await pump({"op":"selectBot","id":other_bot})
                            s=await pump({"op":"botDelete"})
                            assert s["selectedBot"] is None and [b["id"] for b in s["bots"]["bots"]]==[bot]
                            s=await pump({"op":"selectBot","id":bot})
                            s=await pump({"op":"mode","mode":"chats"})
                            assert s["selected"]==created and s["state"]["botLineId"]==bot
                            # fresh panel with old saved foreign selection: original
                            # restore returns null; never reads another workspace.
                            await pump({"op":"leave"})
                            scope={**scope,"generation":2}
                            s=await pump({"op":"mount","scope":scope,"state":{"mode":"chats","conversationId":foreign_chat}})
                            assert s["selected"] is None and s["snapshot"] is None
                            assert "blocked " not in audit.read_text()
                            assert f"ready {p.process('agent').process.pid}" in audit.read_text().splitlines()
                            await pump({"op":"leave"})
                            proof={"authRefusal":unauth.status_code,"foreignRefusal":rejected["error"]["code"],
                                   "listCountBefore":26,"nativeCreated":True,"originalEvent":True,"noModelRefusal":refused,"botManagement":True,"groupManagement":True,"scheduledRoutineLifecycle":True,
                                   "chatFrameShapes":frame["shapes"],"botFrameShapes":bot_frame["shapes"],
                                   "routeCalls":observed,"networkAudit":audit.read_text()}
                            print("PASS original authenticated window + Host + official Agent: native list pagination, restore, rename, pin, authoritative event, model refusal, archive, create, bot thread/management/group/schedule, stale/foreign selection, egui frames")
                            print(json.dumps(proof,indent=2))
                        finally:
                            driver.stdin.close()
                            assert await asyncio.wait_for(driver.wait(),10)==0
        finally:
            lock.close()
        if output:output.write_text(json.dumps(proof,indent=2))

if __name__ == "__main__":
    asyncio.run(main())

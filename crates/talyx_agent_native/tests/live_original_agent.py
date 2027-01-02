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
sys.path[:0] = [str(ROOT), str(ROOT / "sdk"), str(ROOT / "modules")]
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
    if event=="import" and args[0]=="talyx_agent_store_native" and args[1]:
        with path.open("a") as f:f.write(f"native_store {os.getpid()} {args[1]}\\n")
    target=None
    if event=="socket.connect" and isinstance(args[1],tuple):target=args[1][0]
    elif event=="socket.getaddrinfo":target=args[0]
    if target is not None and not local(target):
        with path.open("a") as f:f.write(f"blocked {os.getpid()} {target}\\n")
        raise PermissionError("Disposable Agent fixture forbids non-loopback network")
sys.addaudithook(audit)
'''


def prepare_native_fixture(modules):
    """Stage a verified module artifact only in a disposable original Worker."""
    source = os.environ.get("TALYX_AGENT_NATIVE_BUNDLE_FIXTURE")
    enabled = os.getenv("TALYX_AGENT_NATIVE_STORE") == "1"
    if source:
        from agent.backend.native_bundle import verify_manifest
        binary, _ = verify_manifest(Path(source))
        target = modules / "agent" / "native" / "store"
        shutil.copytree(binary.parent, target)
        if enabled:
            assert os.getenv("TALYX_AGENT_NATIVE_BUNDLE") == "1"
            return target / binary.name
        return None  # Default Worker sees the artifact but never activates it.
    if enabled:
        assert os.getenv("TALYX_AGENT_NATIVE_BUNDLE") != "1"
        target = modules / "talyx_agent_store_native.so"
        shutil.copyfile(Path(os.environ["TALYX_AGENT_NATIVE_STORE_EXTENSION"]).resolve(), target)
        return target
    return None


async def check_native_settings(client, session, ws, root, workspace_folder, binary):
    driver=await asyncio.create_subprocess_exec(str(binary),stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE)
    observed=[]
    scope=None
    generation=0
    async def command(command):
        driver.stdin.write(json.dumps(command).encode()+b"\n");await driver.stdin.drain()
        line=await asyncio.wait_for(driver.stdout.readline(),20)
        assert line, "native settings driver exited"
        return json.loads(line)
    async def pump(command_value):
        state=await command(command_value)
        pending=deque(state["requests"])
        n=0
        while pending:
            n+=1
            assert n<80
            req=pending.popleft()
            assert req["scope"]==scope and req["operation"]!="credential"
            headers={"x-talyx-session":session}
            if scope["workspaceId"] is not None:headers["x-talyx-workspace"]=scope["workspaceId"]
            response=await client.post("/m/agent/settings",headers=headers,json={"operation":req["operation"],"value":req["value"]})
            assert response.is_success,(req["operation"],response.json())
            observed.append((scope["view"],scope["level"],req["operation"],response.status_code))
            state=await command({"op":"accept","response":{"id":req["id"],"scope":scope,"result":{"Ok":response.json()}}})
            assert state["error"] is None,state["error"]
            pending.extend(state["requests"])
        return state
    async def mount(view, level="global", workplace=None):
        nonlocal scope,generation
        generation+=1
        scope={"view":view,"level":level,"workspaceId":workplace,"viewId":f"fixture-{generation}","generation":generation}
        return await pump({"op":"mount","scope":scope})
    try:
        s=await mount("general_settings")
        original=s["page"]["defaults"]["autoCompact"]
        f=await pump({"op":"frame"})
        assert f["shapes"]>15
        s=await pump({"op":"default","key":"autoCompact","value":not original})
        assert s["page"]["defaults"]["autoCompact"] is not original
        s=await pump({"op":"default","key":"autoCompact","value":original})
        assert s["page"]["defaults"]["autoCompact"] is original
        s=await mount("chats_settings","workspace",ws)
        original_permission=s["page"]["defaults"]["defaultPermission"]
        s=await pump({"op":"default","key":"defaultPermission","value":"read_only"})
        assert s["page"]["defaults"]["defaultPermission"]=="read_only"
        s=await pump({"op":"reset","key":"defaultPermission"})
        assert s["page"]["defaults"]["defaultPermission"]==original_permission
        s=await mount("chats_settings")
        assert s["page"]["defaults"]["defaultPermission"]==original_permission
        s=await mount("bots_settings","workspace",ws)
        s=await pump({"op":"default","key":"botRunMinutes","value":60})
        assert s["page"]["defaults"]["botRunMinutes"]==60
        s=await pump({"op":"reset","key":"botRunMinutes"})
        assert "botRunMinutes" not in s["page"]["overrides"]
        s=await mount("personalization_settings","workspace",ws)
        text="Disposable workspace instructions only."
        s=await pump({"op":"instructions","text":text})
        assert s["instructions"]==text and (workspace_folder/"AGENTS.md").read_text()==text
        s=await mount("personalization_settings")
        assert s["instructions"]!=text
        s=await mount("models_settings")
        assert not s["settings"]["models"]
        s=await mount("search_settings")
        previous_mode=s["settings"]["search"]["mode"]
        s=await pump({"op":"search","mode":"fixed","source":"exa"})
        assert s["settings"]["search"]["mode"]=="fixed"
        s=await pump({"op":"search","mode":previous_mode,"source":"exa"})
        assert s["settings"]["search"]["mode"]==previous_mode
        s=await mount("skills_settings","global",ws)
        assert isinstance(s["settings"]["skills"]["items"],list)
        s=await mount("knowledge_settings","global",ws)
        knowledge=root/"synthetic-knowledge";knowledge.mkdir()
        s=await pump({"op":"bindFolder","path":str(knowledge)})
        rows=[f for f in s["folders"]["folders"] if Path(f["path"]).resolve()==knowledge.resolve()]
        assert len(rows)==1 and rows[0]["writable"] == 0
        kid=rows[0]["id"]
        s=await pump({"op":"folderAccess","id":kid,"writable":True})
        assert next(f for f in s["folders"]["folders"] if f["id"]==kid)["writable"] == 1
        s=await pump({"op":"folderAccess","id":kid,"writable":False})
        assert next(f for f in s["folders"]["folders"] if f["id"]==kid)["writable"] == 0
        s=await pump({"op":"unbindFolder","id":kid})
        assert not any(f["id"]==kid for f in s["folders"]["folders"])
        s=await mount("usage_settings")
        s=await pump({"op":"usage","group":"day","month":None})
        assert isinstance(s["usage"]["groups"],list)
        s=await mount("limit_settings")
        original_limit=s["settings"]["usage"]["monthlyLimit"]
        s=await pump({"op":"limit","limit":"10"})
        assert s["settings"]["usage"]["monthlyLimit"]=="10"
        s=await pump({"op":"limit","limit":original_limit})
        assert s["settings"]["usage"]["monthlyLimit"]==original_limit
        return {"views":10,"globalNoWorkspace":True,"workspaceScopedDefaults":True,"settingsFrameShapes":f["shapes"],"settingsRouteCalls":observed}
    finally:
        driver.stdin.close()
        assert await asyncio.wait_for(driver.wait(),10)==0


async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT") == "yes"
    binary = Path(sys.argv[1]).resolve()
    output = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
    assert binary.is_file()
    with tempfile.TemporaryDirectory(prefix="talyx-agent-native-fixture-") as td:
        root = Path(td)
        modules = prepare(root / "modules", ())
        shutil.copytree(ROOT / "modules/agent", modules / "agent", ignore=shutil.ignore_patterns("__pycache__"))
        native_store_path = prepare_native_fixture(modules)
        compile(AUDIT, "sitecustomize.py", "exec")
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
                folder=Path((await p.call("platform.workspace.folder",{"workspaceId":ws}))["path"])
                assert folder.is_relative_to(root), folder
                (folder/"native-fixture-note.txt").write_text("Synthetic note; no user files.\n")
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
                        # A 128 KiB original attachment chunk becomes ~175 KiB in
                        # the fixture's base64 JSON line. Bound the test-only
                        # reader explicitly; no original Host limit changes.
                        driver = await asyncio.create_subprocess_exec(str(binary),stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE,limit=512*1024)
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
                            s=await pump({"op":"searchChats","query":"No matching message fixture"})
                            assert s["search"]==[]
                            s=await pump({"op":"searchChats","query":""})
                            s=await pump({"op":"findFiles","query":"native-fixture-note"})
                            assert s["files"]==[{"place":"workspace","path":"/workspace/native-fixture-note.txt"}]
                            s=await pump({"op":"attach","path":"/workspace/native-fixture-note.txt"})
                            assert len(s["attachments"])==1
                            attachment=s["attachments"][0]["id"]
                            assert s["attachments"][0]["label"]=="native-fixture-note.txt"
                            s=await pump({"op":"rules"})
                            assert s["rules"]==[]
                            s=await pump({"op":"exportChat"})
                            exported=folder/s["lastExport"]
                            assert exported.is_file() and exported.read_text().startswith("# Original route changed")
                            s=await pump({"op":"send","text":"No model must refuse (offline)"},expected_refusal=True)
                            assert refused==["model_missing"] and s["snapshot"]["watermark"]==before and not s["snapshot"]["cards"]
                            assert s["attachments"][0]["id"]==attachment
                            s=await pump({"op":"removeAttachment","id":attachment})
                            assert not s["attachments"]
                            # Real original upload routes, fixed synthetic bytes
                            # returned by the test-only picker adapter (no OS picker).
                            s=await pump({"op":"pickFixtureText"})
                            assert len(s["attachments"])==1
                            picked=s["attachments"][0]["id"]
                            assert s["attachments"][0]["label"]=="native-picker-fixture.txt"
                            assert (store/"attachments"/picked).read_bytes()==b"x"*(128*1024+7)
                            wrong=await route("conversation","remove_attachment",{"conversationId":foreign_chat,"attachmentId":picked},foreign,refused=True)
                            assert wrong["error"]["code"]=="target_gone"
                            assert (store/"attachments"/picked).is_file()
                            s=await pump({"op":"removeAttachment","id":picked})
                            assert not s["attachments"] and not (store/"attachments"/picked).exists()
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
                            s=await pump({"op":"create"})
                            to_delete=s["selected"]
                            assert to_delete!=created and len(s["conversations"])==28
                            s=await pump({"op":"deleteChat"})
                            assert s["selected"] is None and len(s["conversations"])==27
                            assert not any(r["id"]==to_delete for r in s["conversations"])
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
                                   "listCountBefore":26,"nativeCreated":True,"originalEvent":True,"noModelRefusal":refused,"botManagement":True,"groupManagement":True,"scheduledRoutineLifecycle":True,"workspaceAttachmentLifecycle":True,"rawPickerSyntheticUpload":True,"rawUploadChunkCount":sum(op=="upload_chunk" for _,op,_ in observed),"exportChat":True,"deleteChat":True,
                                   "chatFrameShapes":frame["shapes"],"botFrameShapes":bot_frame["shapes"],
                                   "routeCalls":observed,"networkAudit":audit.read_text()}
                            print("PASS original authenticated window + Host + official Agent: native list pagination, restore, rename, pin, authoritative event, model refusal, archive, create, bot thread/management/group/schedule, stale/foreign selection, egui frames")
                        finally:
                            driver.stdin.close()
                            assert await asyncio.wait_for(driver.wait(),10)==0
                        settings_binary=binary.with_name("settings_driver")
                        assert settings_binary.is_file()
                        proof.update(await check_native_settings(client,session,ws,root,folder,settings_binary))
                        assert "blocked " not in audit.read_text()
                        proof["networkAudit"]=audit.read_text()
                        if native_store_path:
                            marker = f"native_store {p.process('agent').process.pid} {native_store_path}"
                            assert marker in audit.read_text().splitlines(), audit.read_text()
                            proof["nativeStoreLoaded"] = True
                        print("PASS ten real native settings views: global vs workspace defaults, personalization, search settings, skills, read-only knowledge grant + exact access change, usage, monthly limit; no model/provider credential or external network")
                        print(json.dumps(proof,indent=2))
        finally:
            lock.close()
        if output:output.write_text(json.dumps(proof,indent=2))

if __name__ == "__main__":
    asyncio.run(main())

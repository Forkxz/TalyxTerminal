"""Original Host, original Agent worker + native egui child thread. Fixtures
are seeded only while the previous Host/workers are stopped. Completed
synthetic child, no model, middleware task, tool or external service."""
from __future__ import annotations
import asyncio
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
from types import SimpleNamespace
from collections import deque
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"modules")]
from live_original_agent import AUDIT
from tests.platform.harness import prepare,running
from host.instance import HostInstance
import httpx
import websockets

async def seed(root,ws):
    from agent.backend.store import ConversationStore
    from agent.backend.children import ChildRuns
    from agent.backend.references import References
    store=ConversationStore(root)
    conversation=store.create(ws,title="Synthetic child thread")["id"]
    other=store.create(ws,title="Another synthetic conversation")["id"]
    turn=store.new_turn(conversation,ws,"Original synthetic parent")["id"]
    parent=store.state(turn,"running")
    service=SimpleNamespace(store=store,usage=SimpleNamespace(summary=lambda **kw:{"groups":[]}),
                            runtime_card=lambda turn,card:store.card(turn["conversationId"],turn["id"],card))
    runs=ChildRuns(service)
    child_id=runs.identity(parent,"fixture-task")
    child={"id":child_id,"conversationId":conversation,"turnId":turn,"workspaceId":ws,
          "title":"Completed synthetic child","description":"No model execution","modelId":"fixture","thinking":None,
          "state":"running","detailCursor":0,"steps":0,"lastAction":None,"businessRunning":False,"result":None,
          "createdAt":time.time(),"finishedAt":None}
    runs.save(child)
    child_turn={**parent,"childRunId":child_id}
    for n in range(52):
        runs.detail(child_turn,{"id":f"fixture-{n}","type":"thinking","text":f"Synthetic child detail {n}"})
    runs.detail(child_turn,{"id":"fixture-0","type":"thinking","text":"Authoritative revised detail"})
    runs.save({**runs.read(child_id),"state":"completed","result":"Synthetic final result","finishedAt":time.time()})
    source={"id":"synthetic-source","url":"https://example.invalid/fixture","title":"Synthetic source"}
    target={"module":"fixture","panelType":"fixture.panel","objectId":"synthetic-object"}
    store.card(conversation,turn,{"id":"fixture-summary","type":"summary","title":"Synthetic summary","subtitle":"No execution","openTarget":target})
    rich="## Heading\n\n**Bold** and *emphasis* with `literal code`.\n\n- First\n- Second\n\n| A | B |\n| -- | -- |\n| 1 | 2 |\n\n> Quote\n\n```text\n<not-html>\n```\n\n[Observed](https://example.invalid/fixture)"
    bound=await References(store).answer(parent,rich,[source])
    assert len(bound["references"])==1
    reference=bound["references"][0]["id"]
    store.card(conversation,turn,{"id":"fixture-rich-answer","type":"answer","role":"assistant","text":bound["text"],"references":bound["references"],"sources":[source],"view":None,"attachments":[]})
    store.state(turn,"completed")
    store.close()
    return conversation,other,child_id,reference

async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    binary=Path(sys.argv[1]).resolve();assert binary.is_file()
    output=Path(sys.argv[2]).resolve()
    with tempfile.TemporaryDirectory(prefix="talyx-native-child-live-") as td:
        root=Path(td);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        native_path=None
        if os.getenv("TALYX_AGENT_NATIVE_STORE")=="1":
            native_path=modules/"talyx_agent_store_native.so"
            shutil.copyfile(Path(os.environ["TALYX_AGENT_NATIVE_STORE_EXTENSION"]).resolve(),native_path)
        compile(AUDIT,"sitecustomize.py","exec")
        (modules/"sitecustomize.py").write_text(AUDIT)
        audit=root/"audit.log";os.environ["TALYX_AGENT_NATIVE_AUDIT"]=str(audit)
        data=root/"data/modules/agent";data.mkdir(parents=True)
        (data/"exchange_rates.json").write_text(json.dumps({"date":"fixture","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
        lock=HostInstance(root/"data");lock.acquire({"fixture":"native-child-thread"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                ws=await p.workspace("Temporary child workspace")
                foreign=await p.workspace("Temporary separate workspace")
            # Host fully stopped before synthetic store writes. No simultaneous owner.
            conversation,other,child,reference=await seed(data,ws)
            async with running(root,official_root=modules,wait=("agent",)) as p:
                meta=await p.call("agent.chat",{"operation":{"op":"list_metadata","offset":0}},workspace=ws)
                assert set(meta)=={"result"} and meta["result"]["nextOffset"] is None
                assert {row["id"] for row in meta["result"]["items"]}=={conversation,other}
                assert all(set(row)=={"id","workspaceId","title","updatedAt","kind","pinned","archived"} and row["workspaceId"]==ws for row in meta["result"]["items"])
                assert await p.call("agent.chat",{"operation":{"op":"list_metadata"}},workspace=foreign)=={"result":{"items":[],"nextOffset":None}}
                base=f"http://127.0.0.1:{p.port}"
                scope={"workspaceId":ws,"panelId":"native-child-panel","generation":1}
                recorded=[]
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",proxy=None,origin=base,max_size=None) as bridge:
                    welcome=json.loads((await bridge.recv()).partition(b"\n")[0])
                    assert welcome["t"]=="welcome";session=welcome["session"]
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        async def route(which,op,value,workspace=ws):
                            r=await client.post(f"/m/agent/{which}",headers={"x-talyx-session":session,"x-talyx-workspace":workspace},json={"operation":op,"value":value})
                            recorded.append((which,op,r.status_code))
                            return r
                        # Exact original backend ownership refusal, no synthetic controller response.
                        bad=await route("conversation","child_read",{"conversationId":conversation,"childRunId":child,"after":0},foreign)
                        assert bad.status_code>=400 and bad.json()["error"]["code"]=="target_gone",bad.text
                        bad=await route("conversation","reference",{"referenceId":reference},foreign)
                        assert bad.status_code>=400 and bad.json()["error"]["code"]=="target_gone",bad.text
                        bad=await route("conversation","child_read",{"conversationId":other,"childRunId":child,"after":0})
                        assert bad.status_code>=400 and bad.json()["error"]["code"]=="permission_denied",bad.text
                        driver=await asyncio.create_subprocess_exec(str(binary),stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE)
                        try:
                            async def command(value):
                                driver.stdin.write((json.dumps(value)+"\n").encode())
                                await driver.stdin.drain()
                                raw=await asyncio.wait_for(driver.stdout.readline(),20)
                                assert raw
                                return json.loads(raw)
                            async def pump(value):
                                state=await command(value)
                                pending=deque(state["requests"])
                                count=0
                                while pending:
                                    count+=1
                                    assert count<200,"native child request loop"
                                    req=pending.popleft()
                                    assert req["scope"]==scope
                                    assert req["operation"] in {"read","list","restore_selection","presence","events","child_read","reference"}
                                    response=await route(req["route"],req["operation"],req["value"])
                                    assert response.status_code==200,response.text
                                    body=response.json()
                                    state=await command({"op":"accept","response":{"id":req["id"],"scope":scope,"result":{"Ok":body}}})
                                    assert state["error"] is None,state["error"]
                                    pending.extend(state["requests"])
                                return state
                            state=await pump({"op":"mount","scope":scope,"state":{"mode":"chats","conversationId":conversation}})
                            assert state["selected"]==conversation and any(card["id"]==child for card in state["snapshot"]["cards"])
                            state=await pump({"op":"selectChild","id":child})
                            assert state["selectedChild"]==child and state["childThread"]["cursor"]==53
                            cards=state["childThread"]["cards"]
                            assert len(cards)==52 and cards[0]["text"]=="Authoritative revised detail"
                            assert state["childThread"]["child"]["state"]=="completed"
                            frame=await pump({"op":"frame"});assert frame["shapes"]>0
                            state=await pump({"op":"stopChild","id":child});assert state["accepted"] is False
                            state=await pump({"op":"closeChild"});assert state["selectedChild"] is None and state["childThread"] is None
                            # Only typed intents are drained; never open a URL, OS file or panel.
                            rich_frame=await pump({"op":"frame"});assert rich_frame["shapes"]>0
                            unbound=await pump({"op":"openReference","card":"fixture-rich-answer","id":"unbound"})
                            assert unbound["accepted"] is False and not unbound["navigation"]
                            referenced=await pump({"op":"openReference","card":"fixture-rich-answer","id":reference})
                            assert referenced["navigation"]==[{"scope":scope,"conversationId":conversation,"target":{"kind":"source","url":"https://example.invalid/fixture"}}]
                            sourced=await pump({"op":"openSource","card":"fixture-rich-answer","url":"https://example.invalid/fixture"})
                            assert sourced["navigation"]==referenced["navigation"]
                            target=await pump({"op":"openTarget","card":"fixture-summary"})
                            assert target["navigation"]==[{"scope":scope,"conversationId":conversation,"target":{"kind":"object","module":"fixture","panelType":"fixture.panel","objectId":"synthetic-object"}}]
                            await pump({"op":"leave"})
                        finally:
                            driver.stdin.close();assert await asyncio.wait_for(driver.wait(),10)==0
                audit_text=audit.read_text()
                assert "blocked " not in audit_text
                assert f"ready {p.process('agent').process.pid}" in audit_text.splitlines()
                if native_path:
                    assert f"native_store {p.process('agent').process.pid} {native_path}" in audit_text.splitlines()
                proof={"nativeStoreLoaded":bool(native_path),"actualChildDetails":52,"actualCursor":53,"childFrameShapes":frame["shapes"],
                       "foreignWorkspaceRefusal":"target_gone","foreignParentRefusal":"permission_denied",
                       "completedChildStopRefused":True,"richFrameShapes":rich_frame["shapes"],"scopedReferenceIntent":True,"metadataCompatibility":True,"routeCalls":recorded,"networkAudit":audit_text}
                print("PASS original authorized child_read and rich reference routes, metadata compatibility, exact foreign scope refusals, native egui frames and typed navigation only; no execution")
                print(json.dumps(proof,indent=2));output.write_text(json.dumps(proof,indent=2))
        finally:lock.close()

if __name__=="__main__":asyncio.run(main())

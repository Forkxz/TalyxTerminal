"""Original ChildRuns durable journal, synthetic parent/card/usage fixtures.
No middleware task, model, external tool, network or live child executes."""
from __future__ import annotations
import asyncio
import itertools
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as original
from agent.backend.children import ChildRuns
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);results=[];events=[]
    def keep(value):
        results.append(json.loads(json.dumps(value,ensure_ascii=False)))
        return value
    def refuse(code,f):
        try:f()
        except ContractError as exc:assert exc.code==code;keep(exc.to_dict())
        else:raise AssertionError(code)
    with patch.object(original.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(original,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")):
        store=original.ConversationStore(root,on_event=events.append)
        assert (store._native_core is native)==enabled
        conversation=keep(store.create("workspace-a"))["id"]
        other=keep(store.create("workspace-a"))["id"]
        turn=keep(store.new_turn(conversation,"workspace-a","Synthetic"))["id"]
        parent=keep(store.state(turn,"running"))
        calls=[]
        service=SimpleNamespace(store=store,usage=SimpleNamespace(summary=lambda **kw:{"groups":[{"amounts":{"USD":"0.01"}}]}),
                                runtime_card=lambda turn,card:store.card(turn["conversationId"],turn["id"],card),
                                schedule=lambda *a,**kw:calls.append((a,kw)))
        runs=ChildRuns(service)
        identity=runs.identity(parent,"fixture-child")
        child={"id":identity,"conversationId":conversation,"turnId":turn,"workspaceId":"workspace-a","title":"Synthetic child α","description":"fixture","modelId":"fixture","thinking":None,"state":"running","detailCursor":0,"steps":0,"lastAction":None,"businessRunning":False,"result":None,"createdAt":original.time.time(),"finishedAt":None}
        keep(runs.save(child))
        refuse("target_gone",lambda:runs.read("missing"))
        refuse("target_gone",lambda:runs.read(identity,"workspace-b",conversation))
        refuse("permission_denied",lambda:runs.read(identity,"workspace-a",other))
        keep(runs.read(identity,"workspace-a",conversation))
        child_turn={**parent,"childRunId":identity}
        keep(runs.detail(child_turn,{"id":"model_1","type":"process_group","steps":[{"id":"step1","title":"model","state":"running"}]}))
        keep(store.call(turn,"fixture-tool","receipt","fixture_no_execution",{},child_run_id=identity))
        keep(runs.detail(child_turn,{"id":"process_1","type":"process_group","steps":[{"id":"step-tool","title":"Synthetic step","state":"running"}]}))
        assert runs.read(identity)["steps"]==2 and runs.read(identity)["lastAction"]=="Synthetic step"
        keep(runs.detail(child_turn,{"id":"model_1","type":"process_group","steps":[{"id":"step1","title":"model","state":"completed"}]}))
        keep(runs.detail(child_turn,{"id":"child-task","type":"task","state":"running"}))
        assert runs.read(identity)["businessRunning"] and store.pending_business_turns(conversation)==[turn]
        keep(runs.detail(child_turn,{"id":"child-task","type":"result","state":"completed"}))
        assert not runs.read(identity)["businessRunning"]
        for n in range(52):
            runs.detail(child_turn,{"id":f"synthetic-{n}","type":"thinking","text":f"fixture {n}"})
        page=keep(runs.details(identity,"workspace-a",conversation))
        assert len(page["items"])==50 and page["nextAfter"] is not None
        keep(runs.details(identity,"workspace-a",conversation,page["nextAfter"]))
        refuse("permission_denied",lambda:runs.details(identity,"workspace-a",other))
        before=len(events)
        try:
            with store.transaction():
                runs.detail(child_turn,{"id":"must-rollback","type":"thinking","text":"fixture"})
                raise RuntimeError("fixture rollback")
        except RuntimeError:pass
        assert len(events)==before and not store.pending_events
        assert store.db.execute("SELECT 1 FROM child_details WHERE card_id='must-rollback'").fetchone() is None
        async def stop():
            # No actual active task or provider. Original stop state/ownership
            # only, parent remains running so no schedule action.
            return await runs.stop(identity,"workspace-a",conversation)
        keep(asyncio.run(stop()))
        assert not calls and not runs.active and runs.read(identity)["state"]=="cancelled"
        keep(store.state(turn,"completed"))
        keep(runs.details(identity,"workspace-a",conversation))
        # Detached second child cleanup in same DB.
        second={**child,"id":"second","state":"completed","result":"completed fixture","finishedAt":original.time.time()}
        keep(runs.save(second))
        asyncio.run(runs.delete(conversation))
        refuse("target_gone",lambda:runs.read(identity))
        refuse("target_gone",lambda:runs.read("second"))
        tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
        raw={row[0]:[tuple(r) for r in store.db.execute(f"SELECT * FROM {row[0]} ORDER BY rowid")] for row in tables}
        store.close()
    return results,events,raw
with tempfile.TemporaryDirectory(prefix="talyx-native-child-oracle-") as td:
    root=Path(td);a=fixture(root/"old",False);b=fixture(root/"native",True)
    assert len(a[0])==len(b[0])
    for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
    assert a[1]==b[1]
    for name,value in a[2].items():assert value==b[2][name],name
    print(f"PASS {len(b[0])} exact child returns/refusals, {len(b[1])} identical committed notifications, {len(b[2])} raw SQLite tables")
    print("PASS scoped child detail pagination, step and business state, rollback, inactive child stop and cleanup; no execution")

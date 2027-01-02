"""Original AgentService lifecycle with synthetic local graph receipts only.
No actual model/provider/tool/capability or external action is executed. Native
and original runner implementations are driven separately through the exact
original scheduler, store, approvals, completion inbox and async cancellation."""
from __future__ import annotations
import asyncio
import itertools
import json
import os
import sqlite3
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(Path(sys.argv[1]).resolve())]
from modules.agent.backend import store as storage
from modules.agent.backend.service import AgentService
from modules.agent.backend.engine import ConversationEngine
from modules.agent.backend.tools import ModelSelectionChanged
from modules.agent.backend.entry import module
from modules.agent.backend.reviews import Reviews
from talyx_sdk import ContractError
from talyx_sdk.process import Codec
from langchain_core.exceptions import ContextOverflowError
from langgraph.errors import GraphRecursionError
from langgraph.checkpoint.sqlite.aio import AsyncSqliteSaver
import aiosqlite
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

class FixtureEngine:
    """Pure deterministic graph boundary; original scheduler/store are real."""
    def __init__(self,service,checkpointer):
        self.service,self.checkpointer=service,checkpointer
        self.calls=[];self.entered=asyncio.Event();self.release=asyncio.Event()
    async def run(self,turn,*,resume=False):
        self.calls.append((turn["id"],turn["text"],resume,bool(turn["businessContinuation"])))
        store=self.service.store
        match turn["text"]:
            case "hold"|"cancel"|"interrupt":
                self.entered.set()
                await self.release.wait()
            case "approval":
                if not resume:
                    a=store.request_approval(turn["id"],"fixture-tool","fixture-receipt","fixture_no_execution",{"synthetic":True},{"risks":["write"]})
                    with store.transaction():store.save_turn({**store.turn(turn["id"]),"interrupts":{"fixture-interrupt":a["id"]}})
                    return False
                else:
                    decisions=Reviews.decisions(store,store.turn(turn["id"]))
                    assert decisions=={"fixture-interrupt":{"type":"approve"}}
                    identity=store.turn(turn["id"])["interrupts"]["fixture-interrupt"]
                    store.consume_approval(identity)  # receipt only, NO execution
                    with store.transaction():store.save_turn({**store.turn(turn["id"]),"interrupts":{}})
            case "business":
                if not turn["businessContinuation"]:
                    store.call(turn["id"],"synthetic-business","synthetic-call","fixture_no_execution",{})
                    store.finish_call("synthetic-call",response={"status":"accepted","taskId":"fixture-task"})
                    assert self.service.completions.pending(turn)
                    store.state(turn["id"],"waiting_business")
                    return False
                else:
                    messages=await self.service.completions.drain(turn)
                    assert len(messages)==1 and "synthetic completion" in messages[0].content
                    self.service.completions.consumed(messages)
                    assert not self.service.completions.pending(turn)
            case "contract":
                raise ContractError("fixture_refused","Synthetic refusal")
            case "budget":
                raise ContractError("budget_exceeded","Synthetic budget refusal")
            case "timeout":
                raise TimeoutError()
            case "context":
                raise ContextOverflowError("Synthetic context error")
            case "recursion":
                raise GraphRecursionError("Synthetic step limit")
            case "internal":
                raise RuntimeError("synthetic graph failure")
        inbox=store.drain(turn["id"])
        store.card(turn["conversationId"],turn["id"],{"id":"answer_"+turn["id"],"type":"answer","role":"assistant",
            "text":"Synthetic response"+(" + "+",".join(v["text"] for v in inbox) if inbox else ""),
            "references":[],"sources":[],"view":None,"attachments":[]})
        return True
    def reset_gate(self):
        self.entered=asyncio.Event();self.release=asyncio.Event()

async def scenario(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1)
    fixture_events=[];loop_errors=[];results=[]
    def keep(v):results.append(json.loads(json.dumps(v,ensure_ascii=False)));return v
    def event(header,payload):fixture_events.append([header,payload])
    async def forbidden(*a,**kw):raise AssertionError("Unexpected external capability")
    class Activity:
        def add_task(self,task):return task
    ctx=SimpleNamespace(module_id="agent",call=forbidden,process=SimpleNamespace(send=event,codec=Codec,module=module),
          activity=lambda *a,**kw:Activity(),platform=SimpleNamespace(secret=forbidden,workspace_folder=forbidden))
    loop=asyncio.get_running_loop();previous_handler=loop.get_exception_handler()
    loop.set_exception_handler(lambda _,v:loop_errors.append([v.get("message"),type(v.get("exception")).__name__]))
    try:
      with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(storage,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")):
        service=AgentService(ctx,{"dataDir":root/"data","userDir":root/"user"})
        assert isinstance(service.runners,native.ExecutionCoordinator)==enabled
        assert service.execution is service.runners if enabled else service.execution is None
        store=service.store
        # No providers.start/rates.start or network; configure fixture-only metadata
        # directly via original catalogue. Engine is an explicit nonexecuting adapter.
        service.catalogue.put_connection({"id":"local","name":"Fixture","providerId":"ollama","kind":"local","protocol":"ollama","baseUrl":"http://127.0.0.1:9"})
        service.catalogue.put_model({"id":"m","connectionId":"local","model":"fixture","contextWindow":8192,"tools":True})
        store.configure_defaults({"chatNotification":"never"})
        cp=await aiosqlite.connect(root/"fixture-engine.sqlite");saver=AsyncSqliteSaver(cp);await saver.setup()
        engine=FixtureEngine(service,saver);service.engine=engine
        async def send(cid,text,ws="a",supplemental=True):
            return await service.send(cid,ws,text,include_view=False,supplemental=supplemental)
        async def settled(cid):
            async with asyncio.timeout(5):
                while cid in service.runners:await asyncio.sleep(.001)
        async def refuse(code,call):
            try:await call()
            except ContractError as e:assert e.code==code;keep(e.to_dict())
            else:raise AssertionError(code)
        try:
            cid=keep(store.create("a",model="m",title="Fixture"))["id"]
            foreign=keep(store.create("b",model="m",title="Foreign fixture"))["id"]
            await refuse("target_gone",lambda:send(cid,"forbidden","b"))
            first=keep(await send(cid,"hold"))["id"]
            await asyncio.wait_for(engine.entered.wait(),2)
            task=service.runners.get(cid);service.schedule(cid);assert service.runners.get(cid) is task
            keep(service.queue(cid,"a",{"text":"queued follow-up"}))
            supplement=keep(await send(cid,"supplement"))
            assert supplement["id"]==first
            engine.release.set();await settled(cid)
            assert store.turn(first)["state"]=="completed"
            snap=keep(store.read(cid,"a"))
            assert any("supplement" in c.get("text","") for c in snap["cards"] if c.get("role")=="assistant")
            # Original same runner advances the queued message without duplicate admission.
            assert [x[1] for x in engine.calls[:2]]==["hold","queued follow-up"]
            approval_turn=keep(await send(cid,"approval"))["id"];await settled(cid)
            assert store.turn(approval_turn)["state"]=="waiting_approval"
            approval=store.turn(approval_turn)["interrupts"]["fixture-interrupt"]
            before=len(engine.calls);service.schedule(cid);await settled(cid);assert len(engine.calls)==before
            await refuse("target_gone",lambda:service.decide(approval,"b",1,"allow"))
            await refuse("conflict",lambda:service.decide(approval,"a",2,"allow"))
            keep(await service.decide(approval,"a",1,"allow"));await settled(cid)
            assert store.turn(approval_turn)["state"]=="completed" and store.approval(approval,"a")["state"]=="consumed"
            business=keep(await send(cid,"business"))["id"];await settled(cid)
            saved=store.turn(business);assert saved["state"]=="waiting_business"
            observation={"business":{"terminal":True,"status":"completed"},"task":{"taskId":"fixture-task"},"result":["synthetic completion"]}
            service.completions.put(saved,"synthetic-call",{**observation,"business":{"terminal":False,"status":"running"}})
            assert not service.completions.groups(saved)
            service.completions.put(saved,"synthetic-call",observation)
            service.completions.put(saved,"synthetic-call",observation)
            await settled(cid);assert store.turn(business)["state"]=="completed"
            assert not service.completions.groups(store.turn(business))
            assert store.db.execute("SELECT COUNT(*) FROM completion_inbox").fetchone()[0]==1
            for text,state in [("contract","failed"),("budget","budget_exceeded"),("timeout","failed"),("context","failed"),("recursion","failed"),("internal","failed")]:
                tid=keep(await send(cid,text))["id"];await settled(cid);record=keep(store.turn(tid));assert record["state"]==state
            assert loop_errors==[["Agent graph failed","RuntimeError"]],loop_errors
            # Original post-completion adapter errors and post-commit callback
            # failures must not overwrite the authoritative committed turn.
            notify=service.notify_finished
            async def fail_notify(turn):
                raise ContractError("fixture_notify","Synthetic post-commit callback failure")
            service.notify_finished=fail_notify
            post=keep(await send(cid,"post completion"))["id"];await settled(cid)
            service.notify_finished=notify
            assert store.turn(post)["state"]=="completed"
            assert any(v.get("code")=="fixture_notify" for v in store.read(cid,"a")["cards"])
            deliver=store.on_event
            def fault_after_commit(event):
                deliver(event)
                if event["type"]=="turn" and event["payload"]["state"]=="completed" and event["payload"]["text"]=="commit callback fault":
                    store.on_event=deliver
                    raise ContractError("fixture_commit_callback","Synthetic original post-commit notice fault")
            store.on_event=fault_after_commit
            committed=keep(await send(cid,"commit callback fault"))["id"];await settled(cid)
            store.on_event=deliver
            assert store.turn(committed)["state"]=="completed"
            assert any(v.get("code")=="fixture_commit_callback" for v in store.read(cid,"a")["cards"])
            assert loop_errors==[["Agent graph failed","RuntimeError"]],loop_errors
            engine.reset_gate();tid=keep(await send(cid,"cancel"))["id"];await asyncio.wait_for(engine.entered.wait(),2)
            keep(await service.stop(cid,"a"));await settled(cid);assert store.turn(tid)["state"]=="cancelled"
            engine.reset_gate();tid=keep(await send(cid,"interrupt"))["id"];await asyncio.wait_for(engine.entered.wait(),2)
            task=service.runners.get(cid);task.cancel();await asyncio.gather(task,return_exceptions=True);await settled(cid)
            assert store.turn(tid)["state"]=="interrupted"
            final=keep(await send(cid,"final"))["id"];await settled(cid);assert store.turn(final)["state"]=="completed"
            keep(store.read(cid,"a"));keep(store.events(cid,"a"));assert len(service.runners)==0
            # Native GraphAttempt must drive the original engine.run adapter
            # across the only original model-selection continuation exception.
            graph=ConversationEngine(service,saver)
            rebuild=[]
            async def fixture_invoke(turn,*,resume,continuation):
                rebuild.append((resume,continuation))
                if len(rebuild)==1:raise ModelSelectionChanged()
                return True
            graph._invoke=fixture_invoke
            assert await graph.run(store.turn(final),resume=True)
            assert rebuild==[(True,False),(False,True)]
            keep(rebuild)
            # Old interrupted completion receipts may be consumed by the next
            # matching scope, never by a different child. Payloads may be any JSON.
            old=store.new_turn(cid,"a","old fixture")
            store.state(old["id"],"interrupted")
            observation={"business":{"terminal":True,"status":"completed"},"task":{},"result":"old fixture receipt"}
            service.completions.put(old,"old-parent-receipt",observation)
            service.completions.put({**old,"childRunId":"fixture-child"},"old-child-receipt",{**observation,"result":None})
            follow=store.new_turn(cid,"a","fixture follow")
            parent_groups=service.completions.groups(follow)
            child_groups=service.completions.groups({**follow,"childRunId":"fixture-child"})
            assert len(parent_groups)==len(child_groups)==1
            parent_msgs=[m for _,group in parent_groups for m in group]
            child_msgs=[m for _,group in child_groups for m in group]
            assert parent_msgs[0].id!=child_msgs[0].id and "old fixture receipt" in parent_msgs[0].content
            assert child_msgs[0].content.endswith("null")
            keep([[m.id,m.content] for m in parent_msgs+child_msgs])
            service.completions.consumed(parent_msgs)
            assert not service.completions.groups(follow) and service.completions.groups({**follow,"childRunId":"fixture-child"})
            service.completions.consumed(child_msgs)
            store.state(follow["id"],"completed")
            results.extend([json.loads(json.dumps(engine.calls)),loop_errors])
            db={}
            for row in store.db.execute("SELECT name,sql FROM sqlite_master WHERE type='table' ORDER BY name"):
                name,definition=row
                if "WITHOUT ROWID" in (definition or "").upper():
                    db[name]=sorted([tuple(v) for v in store.db.execute(f"SELECT * FROM {name}")],key=repr)
                else:
                    db[name]=[tuple(v) for v in store.db.execute(f"SELECT * FROM {name} ORDER BY rowid")]
        finally:
            for task in list(service.runners.values()):task.cancel()
            await asyncio.gather(*service.runners.values(),return_exceptions=True)
            await cp.close();store.close();service.catalogue.close();service.usage.close()
      return results,fixture_events,db
    finally:loop.set_exception_handler(previous_handler)

def coordinator_oracle():
    # Actual asyncio handles are retained by Rust and exact identity/epoch
    # prevents stale callbacks or duplicate graph/durable receipts.
    async def test():
        c=native.ExecutionCoordinator()
        hold=asyncio.Event();t1=asyncio.create_task(hold.wait());t2=asyncio.create_task(hold.wait())
        try:
            g=c.reserve("a","w",True);assert c.reserve("a","w",False) is None;c.attach("a",g,t1)
            assert c.get("a") is t1 and list(c.values())==[t1]
            turn={"id":"t","conversationId":"a","workspaceId":"w","state":"waiting_approval"}
            assert c.begin_pass("a",g,turn,False,t1) is None
            token,resume=c.begin_pass("a",g,turn,True,t1);assert resume
            def bad(f):
                try:f()
                except RuntimeError:pass
                else:raise AssertionError("invalid execution transition accepted")
            bad(lambda:c.begin_pass("a",g,turn,True,t1))
            bad(lambda:c.prepare_outcome("a",g,token,"t","complete"))
            assert c.engine_result("a",g,token,"t",True)
            bad(lambda:c.engine_result("a",g,token,"t",True))
            assert c.prepare_outcome("a",g,token,"t","complete")=="completed"
            bad(lambda:c.prepare_outcome("a",g,token,"t","contract"))
            bad(lambda:c.acknowledge("a",g,token,"t","completed",{**turn,"state":"running"}))
            bad(lambda:c.acknowledge("a",g,token,"t","completed",{**turn,"state":"completed","workspaceId":"foreign"}))
            c.acknowledge("a",g,token,"t","completed",{**turn,"state":"completed"})
            c.end_pass("a",g,token,"t")
            assert not c.retire("a",g,t2) and not c.retire("a",g,t1)
            t1.cancel();await asyncio.gather(t1,return_exceptions=True);assert c.retire("a",g,t1)
            new=c.reserve("a","w",False);c.attach("a",new,t2)
            assert new>g and not c.retire("a",g,t1)
            bad(lambda:c.begin_pass("a",new,{**turn,"workspaceId":"foreign"},True,t2))
            bad(lambda:c.begin_pass("a",new,{**turn,"state":"queued"},False,t1))
            token,resume=c.begin_pass("a",new,{**turn,"state":"queued"},False,t2);assert not resume
            c.mark_stopping("t");assert c.prepare_outcome("a",new,token,"t","cancel")=="cancelled"
            c.acknowledge("a",new,token,"t","cancelled",{**turn,"state":"cancelled"})
            c.end_pass("a",new,token,"t")
            t2.cancel();await asyncio.gather(t2,return_exceptions=True)
            assert c.retire("a",new,t2) and len(c)==0
            attempt=native.GraphAttempt(True,False);assert attempt.start()==(True,False)
            attempt.selection_changed();assert attempt.start()==(False,True);attempt.finish()
            bad(attempt.start)
        finally:
            t1.cancel();t2.cancel();await asyncio.gather(t1,t2,return_exceptions=True)
    asyncio.run(test())
with tempfile.TemporaryDirectory(prefix="talyx-execution-oracle-") as td:
    root=Path(td);a=asyncio.run(scenario(root/"original",False));b=asyncio.run(scenario(root/"native",True))
    assert len(a[0])==len(b[0])
    for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
    assert a[1]==b[1]
    for k,v in a[2].items():assert v==b[2][k],k
    coordinator_oracle()
    print(f"PASS {len(b[0])} exact original scheduler/results, {len(b[1])} identical original SDK event notices, {len(b[2])} raw SQLite tables")
    print("PASS native exact asyncio runner identity/generation, duplicate/stale rejection, approval pause/resume, queued/supplement, business continuation exactly once, terminal acknowledgments, stop/interrupted/error, original graph selection rebuild; zero actual model/tool/capability dispatch")

"""Original ChildDisplay and ChildRuns with inert local handlers only.

No provider, model, tools, subprocesses or external task execution.
"""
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
from agent.backend.children import ChildDisplay, ChildRuns, CHILD
from langchain_core.messages import ToolMessage
from langgraph.errors import GraphInterrupt
from langgraph.types import Command
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);returns=[];events=[]
    def keep(v):
        returns.append(json.loads(json.dumps(v,ensure_ascii=False)))
        return v
    with patch.object(original.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(original,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")):
        store=original.ConversationStore(root,on_event=events.append)
        conversation=store.create("workspace-a",model="fixture")["id"]
        other=store.create("workspace-a")["id"]
        turn=store.new_turn(conversation,"workspace-a","Synthetic parent")["id"]
        parent=store.state(turn,"running")
        scheduled=[]
        service=SimpleNamespace(store=store,usage=SimpleNamespace(summary=lambda **kw:{"groups":[]}),
            runtime_card=lambda turn,card:store.card(turn["conversationId"],turn["id"],card),
            execution_conversation=lambda turn:store.conversation(turn["conversationId"],turn["workspaceId"]),
            schedule=lambda *a,**kw:scheduled.append((a,kw)))
        runs=ChildRuns(service);service.children=runs
        assert (runs.execution is not None)==enabled
        display=ChildDisplay(service,parent)
        def req(id):
            return SimpleNamespace(tool_call={"id":id,"name":"task","args":{"description":"Synthetic inert result"}})
        def identity(request):return runs.identity(parent,request.tool_call["id"])
        async def text(request):
            ctx=CHILD.get()
            assert ctx["childRunId"]==identity(request) and ctx["workspaceId"]=="workspace-a" and ctx["id"]==turn
            assert runs.active.get(identity(request)) is asyncio.current_task()
            return ToolMessage(content="Fixture completed",tool_call_id=request.tool_call["id"])
        async def command(request):
            return Command(update={"messages":[await text(request)]})
        async def interrupt(request):
            raise GraphInterrupt(())
        async def failed(request):
            raise ValueError("Fixture error")
        async def blocked(request):
            entered.set()
            await asyncio.Event().wait()
        for id,handler in [("text",text),("command",command)]:
            r=req(id);result=await display.awrap_tool_call(r,handler)
            keep(result.update["messages"][0].content if isinstance(result,Command) else result.content)
            keep(runs.read(identity(r)))
            assert not runs.active and CHILD.get() is None
        r=req("interrupt")
        try:await display.awrap_tool_call(r,interrupt)
        except GraphInterrupt:keep("interrupt")
        else:raise AssertionError("interrupt not propagated")
        keep(runs.read(identity(r)))
        assert runs.read(identity(r))["state"]=="waiting_approval"
        keep((await display.awrap_tool_call(r,text)).content);keep(runs.read(identity(r)))
        r=req("failure")
        try:await display.awrap_tool_call(r,failed)
        except ValueError as exc:keep(str(exc))
        else:raise AssertionError("error not propagated")
        assert not runs.active and CHILD.get() is None
        keep(runs.read(identity(r)))
        entered=asyncio.Event();r=req("stop")
        wrapper=asyncio.create_task(display.awrap_tool_call(r,blocked));await entered.wait()
        assert runs.active.get(identity(r)) is not None
        for ws,cid,code in [("workspace-b",conversation,"target_gone"),("workspace-a",other,"permission_denied")]:
            try:await runs.stop(identity(r),ws,cid)
            except ContractError as exc:assert exc.code==code;keep(exc.to_dict())
            else:raise AssertionError("foreign stop accepted")
        assert not wrapper.done()
        keep(await runs.stop(identity(r),"workspace-a",conversation))
        keep((await wrapper).content);keep(runs.read(identity(r)))
        assert not runs.active
        keep((await display.awrap_tool_call(r,failed)).content)
        entered=asyncio.Event();r=req("cancel")
        wrapper=asyncio.create_task(display.awrap_tool_call(r,blocked));await entered.wait()
        wrapper.cancel()
        try:await wrapper
        except asyncio.CancelledError:keep("parent cancelled")
        else:raise AssertionError("parent cancellation not propagated")
        keep(runs.read(identity(r)))
        assert not runs.active and CHILD.get() is None and not scheduled
        tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
        raw={row[0]:[tuple(r) for r in store.db.execute(f"SELECT * FROM {row[0]} ORDER BY rowid")] for row in tables}
        store.close()
        return returns,events,raw

async def native_receipts():
    e=native.ChildExecution()
    p={"id":"turn","workspaceId":"w","conversationId":"c"}
    c={"id":"child","turnId":"turn","workspaceId":"w","conversationId":"c","state":"running"}
    def refuse(fn):
        try:fn()
        except RuntimeError:return
        raise AssertionError("receipt accepted")
    refuse(lambda:e.reserve({**c,"workspaceId":"other"},p))
    n=e.reserve(c,p);refuse(lambda:e.reserve(c,p))
    t=asyncio.create_task(asyncio.sleep(0));e.attach("child",n,t)
    refuse(lambda:e.prepare("child",n,t,"complete"))
    await t
    assert e.prepare("child",n,t,"complete")=="completed"
    refuse(lambda:e.acknowledge("child",n,{**c,"state":"completed","conversationId":"other"}))
    e.acknowledge("child",n,{**c,"state":"completed"})
    refuse(lambda:e.acknowledge("child",n,{**c,"state":"completed"}))
    assert e.retire("child",n,t)
    n2=e.reserve(c,p);assert n2>n
    assert not e.retire("child",n,t)
    refuse(lambda:e.mark_stop(c,"other","c"))
    assert e.abandon("child",n2) and not e

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-child-execution-") as td:
        root=Path(td);a=await fixture(root/"old",False);b=await fixture(root/"native",True)
        assert len(a[0])==len(b[0])
        for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
        assert a[1]==b[1]
        for name,v in a[2].items():assert v==b[2][name],name
        await native_receipts()
        print(f"PASS {len(b[0])} exact original child middleware returns/refusals, {len(b[1])} exact committed notices, {len(b[2])} raw SQLite tables")
        print("PASS original CHILD context, inert results/Command, interrupt/resume, error, explicit stop/parent cancellation; stale/foreign receipts refused; no external execution")
asyncio.run(main())

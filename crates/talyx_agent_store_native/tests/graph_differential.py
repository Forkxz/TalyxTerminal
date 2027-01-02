"""Exact original graph receipt/projection/review adapters with synthetic
chunks, approved/denied records and replay receipts. No tool, provider,
filesystem operation or network runs; original dispatch is a rejecting stub."""
from __future__ import annotations
import asyncio
from datetime import UTC,datetime
import itertools,json,os,sys,tempfile
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(Path(sys.argv[1]).resolve())]
from modules.agent.backend import store as storage
from modules.agent.backend.projection import ProviderProjection,SUMMARIZING
from modules.agent.backend.providers import projection as provider_projection
from modules.agent.backend.reviews import Reviews,ReviewedCalls
from modules.agent.backend.children import CHILD,ChildRuns
from modules.agent.backend.tools import ToolExecutor
from langchain.agents.middleware import HumanInTheLoopMiddleware
from langchain_core.messages import AIMessage,ToolMessage
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);results=[];events=[];projections=[];contexts=[]
    def keep(v):results.append(json.loads(json.dumps(v,ensure_ascii=False)));return v
    class FixedDatetime:
        @staticmethod
        def now(tz):return datetime(2026,1,1,tzinfo=UTC)
    async def refuse(code,f):
        try:await f()
        except ContractError as exc:assert exc.code==code;keep(exc.to_dict())
        else:raise AssertionError(code)
    with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*0.01),patch.object(storage,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")),patch.object(provider_projection,"datetime",FixedDatetime):
        store=storage.ConversationStore(root,on_event=events.append)
        assert (store._native_core is native)==enabled
        chat=keep(store.create("a",title="Synthetic projection"))["id"]
        turn=keep(store.new_turn(chat,"a","Synthetic parent"))
        store.state(turn["id"],"running")
        def runtime_card(owner,card):
            projections.append([owner["id"],owner.get("childRunId"),json.loads(json.dumps(card,ensure_ascii=False))])
            if "childRunId" in owner:runs.detail(owner,card)
            else:store.card(owner["conversationId"],owner["id"],card)
        service=SimpleNamespace(store=store,runtime_card=runtime_card,
            usage=SimpleNamespace(summary=lambda **kw:{"groups":[]}),
            catalogue=SimpleNamespace(resolve=lambda m:{"contextWindow":8192}),
            context=lambda owner,**kw:contexts.append([owner["id"],owner.get("childRunId"),kw]))
        runs=ChildRuns(service)
        child=runs.identity(turn,"fixture-child")
        runs.save({"id":child,"conversationId":chat,"turnId":turn["id"],"workspaceId":"a","title":"Synthetic child","description":"fixture",
            "modelId":"fixture","thinking":None,"state":"running","detailCursor":0,"steps":0,"lastAction":None,"businessRunning":False,
            "result":None,"createdAt":storage.time.time(),"finishedAt":None})
        child_turn={**turn,"childRunId":child,"modelId":"fixture","thinking":None}
        projection=ProviderProjection(service,turn,16384)
        meta={"turnId":turn["id"]}
        bad={"turnId":"foreign"}
        await projection.on_chat_model_start({},[],run_id="foreign",metadata=bad)
        await projection.on_llm_new_token("not recorded",run_id="foreign")
        summary=SUMMARIZING.set(True)
        try:await projection.on_chat_model_start({},[],run_id="summary",metadata=meta)
        finally:SUMMARIZING.reset(summary)
        await projection.on_llm_new_token("ignored summary",run_id="summary")
        assert not any(v[2].get("id") in {"model_foreign","model_summary"} for v in projections)
        await projection.on_chat_model_start({},[],run_id="run-1",metadata=meta)
        chunk=SimpleNamespace(message=SimpleNamespace(content_blocks=[{"type":"reasoning","reasoning":"Fixture reasoning α"}]))
        await projection.on_llm_new_token("draft",run_id="run-1",chunk=chunk)
        await projection.on_llm_new_token(" incremental",run_id="run-1")
        for _ in range(20):next(clock)
        await projection.on_llm_new_token(" final",run_id="run-1")
        message=AIMessage(id="message-1",content=[{"type":"text","text":"Synthetic final"},{"type":"reasoning","reasoning":"Final reasoning"}],
            response_metadata={"citations":[{"url":"https://example.invalid/fixture","title":"Fixture source"}]},
            usage_metadata={"input_tokens":10,"output_tokens":5,"total_tokens":15})
        await projection.on_llm_end(SimpleNamespace(generations=[[SimpleNamespace(message=message)]]),run_id="run-1")
        count=len(projections)
        await projection.on_llm_end(SimpleNamespace(generations=[[SimpleNamespace(message=message)]]),run_id="run-1")
        assert len(projections)==count
        await projection.on_chat_model_start({},[],run_id="error",metadata=meta)
        await projection.on_llm_new_token("failed draft",run_id="error")
        await projection.on_llm_error(RuntimeError("fixture"),run_id="error")
        child_context=CHILD.set(child_turn)
        try:
            await projection.on_chat_model_start({},[],run_id="child-model",metadata=meta)
            await projection.on_llm_new_token("child",run_id="child-model")
            child_msg=AIMessage(id="child-message",content="Synthetic child reply",usage_metadata={"input_tokens":3,"output_tokens":2,"total_tokens":5})
            await projection.on_llm_end(SimpleNamespace(generations=[[SimpleNamespace(message=child_msg)]]),run_id="child-model")
        finally:CHILD.reset(child_context)
        keep(projection.completed);keep(contexts);keep(projections)
        assert projection.completed["message-1"]["text"]=="Synthetic final"
        assert projection.completed["child-message"]["modelStepId"]=="child-model"
        assert contexts[-1][1]==child and contexts[-1][2]["window"]==8192
        # Actual original Reviews sync and decisions, synthetic declared file
        # proposals only; there is no tool implementation or execution.
        reviews=Reviews(service,turn,{})
        reviews.children["tool-child"]=child
        interrupt1=SimpleNamespace(id="i1",value={"tool_call_id":"tool-first","name":"write_file","args":{"file_path":"fixture"}})
        interrupt2=SimpleNamespace(id="i2",value={"tool_call_id":"tool-child","name":"write_file","args":{"file_path":"fixture-child"}})
        mapping=keep(reviews.sync([interrupt1,interrupt2]))
        assert keep(reviews.sync([interrupt1,interrupt2]))==mapping
        assert len(store.db.execute("SELECT id FROM approvals").fetchall())==2
        assert keep(Reviews.decisions(store,store.turn(turn["id"])))=={}
        keep(store.decide(mapping["i1"],"a",1,"allow"))
        keep(store.consume_approval(mapping["i1"]))
        assert keep(Reviews.decisions(store,store.turn(turn["id"])))=={}
        keep(store.decide(mapping["i2"],"a",1,"deny","Fixture decline α"))
        decisions=keep(Reviews.decisions(store,store.turn(turn["id"])))
        assert decisions=={"i2":{"type":"reject","message":"Fixture decline α"},"i1":{"type":"approve"}}
        try:Reviews.decisions(store,{**store.turn(turn["id"]),"workspaceId":"foreign"})
        except ContractError as exc:assert exc.code=="target_gone";keep(exc.to_dict())
        else:raise AssertionError("foreign approval receipt")
        # Existing middleware output projection, not actual handler execution:
        # parent base middleware returns a harmless scripted ToolMessage.
        async def synthetic_reply(self,request,handler):
            assert handler is None
            return ToolMessage(content=request.fixture_content,tool_call_id=request.tool_call["id"])
        middleware=ReviewedCalls(store,turn["id"],interrupt_on={})
        with patch.object(HumanInTheLoopMiddleware,"awrap_tool_call",synthetic_reply):
            for tool in ("tool-first","tool-child"):
                for content in ['{"status":"completed","result":"α"}',"plain α",[{"type":"text","text":"fixture α"}]]:
                    result=await middleware.awrap_tool_call(SimpleNamespace(tool_call={"id":tool},fixture_content=content),None)
                    keep(result.content)
        # Replay exact previous receipts only; _dispatch is an asserting stub.
        executor=ToolExecutor(service,turn,[])
        async def forbidden_dispatch(*args,**kw):raise ContractError("fixture_dispatch_refused","No operation dispatched")
        executor._dispatch=forbidden_dispatch
        store.call(turn["id"],"done","record1","fixture.action",{"x":1})
        store.finish_call("record1",response={"status":"completed","callId":"record1","result":{"synthetic":True}})
        store.call(turn["id"],"started","record2","fixture.action",{})
        store.call(turn["id"],"failed","record3","fixture.action",{})
        store.finish_call("record3",error={"code":"fixture_failed"})
        keep(await executor._perform("fixture.action",{"x":1},"done"))
        keep(await executor._perform("fixture.action",{},"started"))
        keep(await executor._perform("fixture.action",{},"failed"))
        await refuse("fixture_dispatch_refused",lambda:executor._perform("fixture.action",{"x":2},"done"))
        # Exact original graph stream algorithm vs native registry. No actual
        # graph/provider, only original chunk semantics, duplicate interrupt
        # replacement, ordering and streamed todo receipts.
        chunks=[("values",{"messages":["fixture"],"todos":[{"content":"A","status":"pending"}]}),
                ("messages",None),("values",{"messages":["fixture-2"],"todos":[{"content":"A","status":"pending"}]}),
                ("values",{"__interrupt__":[SimpleNamespace(id="a",value=1),SimpleNamespace(id="b",value=2)]}),
                ("values",{"__interrupt__":[SimpleNamespace(id="a",value=3)],"todos":[]})]
        if enabled:
            stream=native.GraphStream();emitted=[]
            for mode,chunk in chunks:
                if mode=="values":
                    todo=stream.push(mode,chunk)
                    if todo is not None:emitted.append(todo)
            result=stream.finish()
            assert stream.after_graph(False)=="interrupt"
        else:
            result={};interrupts={};displayed=None;emitted=[]
            for mode,chunk in chunks:
                if mode=="values":
                    if "todos" in chunk and chunk["todos"]!=displayed:
                        displayed=chunk["todos"]
                        if displayed:emitted.append(displayed)
                    if "__interrupt__" in chunk:interrupts.update({i.id:i for i in chunk["__interrupt__"]})
                    else:result=chunk
            result={**result,**({"__interrupt__":tuple(interrupts.values())} if interrupts else {})}
        keep([emitted,result.get("messages"),[(r.id,r.value) for r in result["__interrupt__"]]])
        assert [(r.id,r.value) for r in result["__interrupt__"]]==[("a",3),("b",2)]
        if enabled:
            for stop,messages,business in [(True,False,False),(False,True,False),(False,False,True),(False,False,False)]:
                stream=native.GraphStream();stream.push("values",{"messages":[]});stream.finish()
                choice=stream.after_graph(stop)
                if stop:assert choice=="cancel"
                else:
                    assert choice=="drain" and stream.after_drain(messages)==messages
                    if not messages:assert stream.after_business(business)==business
                try:stream.after_graph(False)
                except RuntimeError:pass
                else:raise AssertionError("duplicate graph receipt accepted")
        db={r[0]:[tuple(v) for v in store.db.execute(f"SELECT * FROM {r[0]} ORDER BY rowid")] for r in store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")}
        store.close()
    return results,events,db
with tempfile.TemporaryDirectory(prefix="talyx-native-graph-oracle-") as td:
    root=Path(td);a=asyncio.run(fixture(root/"original",False));b=asyncio.run(fixture(root/"native",True))
    assert len(a[0])==len(b[0])
    for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
    assert a[1]==b[1]
    for name,rows in a[2].items():assert rows==b[2][name],name
    print(f"PASS {len(b[0])} exact graph/review/callback/replay results, {len(b[1])} identical committed notifications, {len(b[2])} raw SQLite tables")
    print("PASS stale/duplicate/foreign callback, review decision mapping and synthetic prior receipt only; original tool dispatch rejecting stub, no provider/filesystem/network execution")

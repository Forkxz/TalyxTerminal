"""Original History with genuine disposable AsyncSqliteSaver and inert messages.
No model, provider, real tool, undo, external action or user data is used.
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
import aiosqlite
from langchain_core.messages import AIMessage,HumanMessage,ToolMessage
from langgraph.checkpoint.base import empty_checkpoint
from langgraph.checkpoint.sqlite.aio import AsyncSqliteSaver
from agent.backend import store as original
from agent.backend import history as history_module
from agent.backend import checkpoints
from agent.backend.children import ChildRuns
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);results=[];events=[];scheduled=[]
    def uid():return SimpleNamespace(hex=f"{next(ids):032x}")
    def keep(v):results.append(json.loads(json.dumps(v,ensure_ascii=False)));return v
    def refuse(code,fn):
        try:fn()
        except ContractError as exc:assert exc.code==code;keep(exc.to_dict())
        else:raise AssertionError("boundary refusal expected")
    root.mkdir()
    with patch.object(original.time,"time",side_effect=lambda:1700000000+next(clock)*.001),patch.object(original,"uuid4",side_effect=uid),patch.object(history_module,"uuid4",side_effect=uid):
        store=original.ConversationStore(root/"data",on_event=events.append)
        async with aiosqlite.connect(root/"checkpoint.sqlite") as conn:
            saver=AsyncSqliteSaver(conn);await saver.setup()
            service=SimpleNamespace(store=store,root=root,engine=SimpleNamespace(checkpointer=saver),
                usage=SimpleNamespace(summary=lambda **kw:{"groups":[]}),
                runtime_card=lambda turn,card:store.card(turn["conversationId"],turn["id"],card),
                schedule=lambda cid:scheduled.append(cid),
                record_user=lambda turn:scheduled.append(("record",turn["id"])),
                attachment=lambda *a: (_ for _ in ()).throw(AssertionError("Unexpected attachment")))
            children=ChildRuns(service);service.children=children
            h=history_module.History(service)
            c=store.create("w",title="Fixture history")["id"]
            other=store.create("foreign")["id"]
            turn=store.new_turn(c,"w","Fixture user")
            uid_user=turn["messageId"];tid=turn["id"]
            user=json.loads(store.db.execute("SELECT value FROM cards WHERE id=?",(uid_user,)).fetchone()[0])
            store.card(c,tid,{**user,"checkpointId":None})
            clean=[HumanMessage(content="Fixture",id="m-user"),
                AIMessage(content="",id="m-ai",tool_calls=[{"name":"fixture_no_execution","args":{},"id":"fixture","type":"tool_call"}]),
                ToolMessage(content="Inert receipt",tool_call_id="fixture",id="m-tool"),
                AIMessage(content="Fixture answer",id="m-answer")]
            dirty=[*clean,AIMessage(content="",id="m-dirty",tool_calls=[{"name":"fixture_no_execution","args":{},"id":"pending","type":"tool_call"}])]
            async def point(parent,index,messages):
                cp=empty_checkpoint();cp.update(id=f"00000000-0000-0000-0000-{index:012d}",ts="2026-01-01T00:00:00+00:00",
                    channel_values={"messages":messages},channel_versions={"messages":index})
                return await saver.aput(parent,cp,{"source":"input","step":index,"parents":{}},{"messages":index})
            p1=await point(checkpoints.config(c),1,clean)
            p2=await point(p1,2,dirty)
            clean_id=p1["configurable"]["checkpoint_id"]
            assert (await h.checkpoint(c))==p2["configurable"]["checkpoint_id"]
            for messages,writes in [(clean,[]),(dirty,[]),(clean,[("task","__interrupt__",None)]),([],[]),(None,[])]:
                keep(h.checkpoint_is_dirty(SimpleNamespace(checkpoint={"channel_values":{"messages":messages}},pending_writes=writes)))
            assert results[-5:]==[False,True,True,False,False]
            assert await h.ensure_clean_head(c)
            keep(h.thread(c));keep(await h.checkpoint(c));assert await h.checkpoint(c)==clean_id
            assert not await h.ensure_clean_head(c)
            with store.transaction():
                store.db.execute("INSERT INTO context_trim_boundaries(conversation,boundary_index,boundary_message_id,trimmed_tool_calls,turn_id,updated_at) VALUES (?,?,?,?,?,?)",(c,3,"m-tool",'["fixture","missing"]',tid,1700000000))
            keep(await h._clamped_trim_boundary(c,h.thread(c)))
            with store.transaction():
                store.db.execute("UPDATE context_trim_boundaries SET boundary_message_id='absent' WHERE conversation=?",(c,))
            keep(await h._clamped_trim_boundary(c,h.thread(c)))
            assert results[-1][0]==3 and results[-1][1]=="m-tool"
            # Existing child record and detail copied through original history
            # branch semantics, no actual child handler or provider.
            child={"id":"child-fixture","conversationId":c,"turnId":tid,"workspaceId":"w","title":"Fixture child","description":"Inert","modelId":"fixture","thinking":None,"state":"completed","detailCursor":0,"steps":0,"lastAction":None,"businessRunning":False,"result":"Inert","createdAt":1700000000,"finishedAt":1700000000}
            children.save(child);children.detail({**turn,"childRunId":"child-fixture"},{"id":"thinking-fixture","type":"thinking","text":"Inert"})
            ref={"id":"ref-fixture","kind":"text","title":"Fixture"}
            store.card(c,tid,{"id":"answer-fixture","type":"answer","role":"assistant","text":"Fixture [[ref:ref-fixture]]","references":[ref],"sources":[],"view":None,"attachments":[],"checkpointId":clean_id})
            refuse("conflict",lambda:h.boundary(c,"w","answer-fixture","assistant"))
            store.state(tid,"completed")
            refuse("target_gone",lambda:h.boundary(c,"foreign","answer-fixture","assistant"))
            refuse("not_found",lambda:h.boundary(c,"w","missing","assistant"))
            refuse("invalid_input",lambda:h.boundary(c,"w","answer-fixture","user"))
            boundary=keep(h.boundary(c,"w","answer-fixture","assistant"))
            keep(h.cards_at(c,boundary[3]))
            new=keep(await h.fork(c,"w","answer-fixture"))
            dest=new["id"];assert await h.checkpoint(dest)==clean_id
            copied=store.read(dest,"w");keep(copied)
            assert any(x.get("type")=="answer" and x.get("role")=="assistant" and "[[ref:ref-fixture]]" not in x["text"] for x in copied["cards"])
            assert store.db.execute("SELECT count(*) FROM child_runs WHERE conversation=?",(dest,)).fetchone()[0]==1
            keep(await h.rewrite(c,"w",uid_user,"Edited fixture",False))
            assert await h.checkpoint(c) is None
            keep(scheduled);assert scheduled[-1]==c
            if enabled:
                try:native.history_record_branch(store,c,"unowned")
                except RuntimeError:pass
                else:raise AssertionError("write outside original transaction")
            tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
            raw={r[0]:[tuple(v) for v in store.db.execute(f"SELECT * FROM {r[0]} ORDER BY rowid")] for r in tables}
            store.close()
    return results,events,raw

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-history-") as td:
        root=Path(td);a=await fixture(root/"old",False);b=await fixture(root/"native",True)
        assert len(a[0])==len(b[0])
        for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
        assert a[1]==b[1]
        for k,v in a[2].items():assert v==b[2][k],k
        print(f"PASS {len(b[0])} exact History/checkpoint boundary comparisons, {len(b[1])} original notices, {len(b[2])} raw SQLite tables")
        print("PASS original AsyncSqliteSaver dirty rewind, trim clamping, scoped fork/reference/child details, rewrite without undo; no provider/tools/actions")
if __name__=="__main__":asyncio.run(main())

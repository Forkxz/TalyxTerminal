"""Real original LangGraph AsyncSqliteSaver ancestry copy and pending writes.
Synthetic checkpoint messages only; no graph/model/tool invocation, user data,
or network. Compare exact saver raw rows plus native receipt refusals.
"""
import asyncio
import os
from pathlib import Path
import sys
import tempfile
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
import aiosqlite
from langchain_core.messages import AIMessage,HumanMessage,ToolMessage
from langgraph.checkpoint.base import empty_checkpoint
from langgraph.checkpoint.sqlite.aio import AsyncSqliteSaver
from agent.backend import checkpoints
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

def cfg(thread,ns="",cp=None):return checkpoints.config(thread,ns,cp)
def idof(n):return f"00000000-0000-0000-0000-{n:012d}"
def child(name,id):return ToolMessage(content="Inert checkpoint receipt",tool_call_id=id,id=id,artifact={"checkpoint_ns":name})

async def qualify(root,enabled):
    root.mkdir()
    receipts=[]
    async with aiosqlite.connect(root/"checkpoints.sqlite") as db:
        saver=AsyncSqliteSaver(db);await saver.setup()
        async def point(parent,index,messages):
            cp=empty_checkpoint();cp.update(id=idof(index),ts="2026-01-01T00:00:00+00:00",
                channel_values={"messages":messages},channel_versions={"messages":index})
            return await saver.aput(parent,cp,{"source":"input","step":index,"parents":{}},{"messages":index})
        p1=await point(cfg("source"),1,[HumanMessage(content="Synthetic only",id="user")])
        await saver.aput_writes(p1,[("messages",[child("write-child","child-write")]),("fixture",{"inert":"value"})],"task1")
        p2=await point(p1,2,[HumanMessage(content="Synthetic only",id="user"),child("child:fixture","child-root"),AIMessage(content="Inert",id="answer")])
        await saver.aput_writes(p2,[("branch",{"fixture":1}),("messages",[AIMessage(content="Inert write",id="write")])],"task2")
        await saver.aput_writes(p2,[("fixture",{"other":2})],"task3")
        c1=await point(cfg("source","child:fixture"),3,[HumanMessage(content="Child",id="child-user")])
        await point(c1,4,[child("nested","child-nested")])
        await point(cfg("source","nested"),5,[AIMessage(content="Nested inert",id="nested-answer")])
        await point(cfg("source","write-child"),6,[AIMessage(content="Write child",id="write-answer")])
        core=native if enabled else None
        await checkpoints.copy_thread(saver,"source","dest",idof(2),native=core)
        for ns,expected in [("",2),("child:fixture",2),("nested",1),("write-child",1)]:
            source=[v async for v in saver.alist(cfg("source",ns))]
            dest=[v async for v in saver.alist(cfg("dest",ns))]
            assert len(source)==len(dest)==expected
            for a,b in zip(source,dest):
                assert a.checkpoint==b.checkpoint and a.metadata==b.metadata and a.pending_writes==b.pending_writes
                assert a.config["configurable"]["checkpoint_id"]==b.config["configurable"]["checkpoint_id"]
                if a.parent_config:
                    assert a.parent_config["configurable"]["checkpoint_id"]==b.parent_config["configurable"]["checkpoint_id"]
                else: assert not b.parent_config
            receipts.append((ns,len(dest),sum(len(v.pending_writes) for v in dest)))
        async def refuse(code,fn):
            try:await fn()
            except ContractError as exc:assert exc.code==code;receipts.append(exc.to_dict())
            else:raise AssertionError("Checkpoint refusal expected")
        await refuse("not_found",lambda:checkpoints.copy_thread(saver,"source","absent",idof(999),native=core))
        await refuse("conflict",lambda:checkpoints.copy_thread(saver,"source","dest",native=core))
        assert await saver.aget_tuple(cfg("dest")) is not None
        # Missing child: partial destination must be removed by original cleanup.
        await point(cfg("broken"),7,[child("missing","missing-child")])
        await refuse("not_found",lambda:checkpoints.copy_thread(saver,"broken","rollback-missing",native=core))
        assert await saver.aget_tuple(cfg("rollback-missing")) is None
        class FaultSaver:
            def __init__(self,mode):self.mode=mode
            def __getattr__(self,name):return getattr(saver,name)
            async def aput(self,*args):
                receipt=await saver.aput(*args)
                if self.mode=="cancel":raise asyncio.CancelledError()
                return receipt
            async def aput_writes(self,*args):
                raise RuntimeError("Synthetic write receipt failure")
        for mode,exc in [("failure",RuntimeError),("cancel",asyncio.CancelledError)]:
            try:await checkpoints.copy_thread(FaultSaver(mode),"source","rollback-"+mode,native=core)
            except exc:receipts.append(mode)
            else:raise AssertionError("Original failure/cancel not propagated")
            assert await saver.aget_tuple(cfg("rollback-"+mode)) is None
        if enabled:
            head=await saver.aget_tuple(cfg("source"))
            foreign=await saver.aget_tuple(cfg("dest"))
            plan=native.CheckpointCopyPlan("source","inert-dest",head,ToolMessage)
            assert plan.take_namespace()[0]==""
            def refuse_native(fn):
                try:fn()
                except RuntimeError:return
                raise AssertionError("Foreign/stale checkpoint receipt accepted")
            refuse_native(lambda:plan.observe(foreign))
            parent=plan.observe(head)
            assert parent["configurable"]["checkpoint_id"]==idof(1)
            plan.observe(await saver.aget_tuple(parent))
            plan.finish_collect()
            target,step=plan.next_step()
            assert target["configurable"]["thread_id"]=="inert-dest"
            refuse_native(lambda:plan.ack_put(cfg("foreign","",step.checkpoint["id"])))
            refuse_native(lambda:plan.ack_write())
            # No actual destination write in this stale-receipt probe.
            assert await saver.aget_tuple(cfg("inert-dest")) is None
        tables=[r[0] for r in await (await db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")).fetchall()]
        raw={}
        for table in tables:
            rows=await (await db.execute(f"SELECT * FROM {table}")).fetchall()
            raw[table]=sorted(rows,key=repr)
            assert not any(str(row[0]).startswith("rollback-") for row in rows)
        return receipts,raw

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-checkpoint-copy-") as td:
        root=Path(td);a=await qualify(root/"old",False);b=await qualify(root/"native",True)
        assert a[0]==b[0],(a[0],b[0])
        for k,v in a[1].items():assert v==b[1][k],k
        print(f"PASS {len(b[0])} exact original checkpoint namespace/lineage/write/refusal comparisons, {len(b[1])} raw real saver tables")
        print("PASS original real AsyncSqliteSaver root+child+nested+pending-write lineage, exact source/dest receipts, missing-child/failure/cancel rollback, existing destination preserved, foreign receipt refused; no graph/model/tools/network")
if __name__=="__main__":asyncio.run(main())

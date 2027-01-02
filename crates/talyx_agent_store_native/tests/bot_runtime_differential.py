"""Actual original BotWorker start/listeners/run/close/reopen using only
inert local streams and a refusing turn adapter. No provider, tool, external
network, real notification, or autonomous task body runs.
"""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as original
from agent.backend.bots.service import Bots
from agent.backend.bots.records import SCHEMA
from agent.backend.bots.worker import BotWorker
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

class Stream:
    def __init__(self,name,cursor=None):
        self.name=name;self.cursor=cursor;self.queue=asyncio.Queue();self.closed=False
    def push(self,item,cursor=None):self.queue.put_nowait((item,cursor))
    def fail(self,exc):self.queue.put_nowait((exc,None))
    async def __aiter__(self):
        while True:
            value,cursor=await self.queue.get()
            if isinstance(value,BaseException):raise value
            if cursor is not None:self.cursor=cursor
            yield value
    async def close(self):self.closed=True

async def eventually(pred):
    async with asyncio.timeout(5):
        while not pred():await asyncio.sleep(.005)

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    events=[];stream_calls=[];admissions=[];notices=[];stops=[];activities=[];changed=[]
    root.mkdir();store=original.ConversationStore(root/"data",on_event=events.append)
    bots=Bots.__new__(Bots);bots.store,bots.db=store,store.db;bots.db.executescript(SCHEMA)
    bots.visible={};bots.sources={};bots.signal_channels={};bots.experience=SimpleNamespace(mode=lambda _: "off")
    streams={}
    async def subscribe(name,params=None,*,workspace=None,cursor=None):
        assert name in {"platform.workspace.changes","platform.modules.changes","platform.signals.changes","fixture.events"}
        if name=="fixture.events":assert workspace=="w" and params=={}
        else:assert workspace is None and params is None
        stream=Stream(name,cursor);streams.setdefault(name,[]).append(stream)
        stream_calls.append((name,workspace,cursor))
        return stream
    async def definitions(name,value):
        assert name=="platform.modules.definitions" and value=={}
        return [{"id":"fixture","name":"Fixture","enabled":True,"state":"ready","contract":{"streams":{"events":{"trigger":True,"description":"Synthetic stream","params":{"type":"object","properties":{},"additionalProperties":False}}}}}]
    async def opened():return ["w"]
    class Activity:
        def add_task(self,task):return task
    def activity(ws,title,origin):activities.append((ws,origin));return Activity()
    async def refuse_wake(cid,workspace,text,*,cause,request_id):
        assert workspace=="w" and text.startswith("Synthetic inert receipt")
        admissions.append((workspace,cause.get("kind"),cause.get("source")))
        raise ContractError("model_missing","Synthetic no execution")
    async def notice(*args,**kw):notices.append((args[0],args[1],args[3]))
    async def stop(cid,ws):stops.append((cid,ws))
    def forbidden(*a,**kw):raise AssertionError("Unexpected real action or scheduling")
    ctx=SimpleNamespace(subscribe=subscribe,call=definitions,platform=SimpleNamespace(open_workspaces=opened),activity=activity)
    bots.agent=SimpleNamespace(ctx=ctx,usage=SimpleNamespace(group_status=lambda bot:{"paused":False},consume_rolled_over_groups=lambda ws:[]),
        wake=refuse_wake,send_admitted=forbidden,schedule=forbidden,stop=stop)
    bots.notify=notice;bots.changed=changed.append
    worker=BotWorker(bots);bots.worker=worker
    assert (worker.runtime is not None)==enabled
    worker.backoff_initial=.01;worker.backoff_max=.05;worker.sub_ready_delay=.01;worker.event_coalesce_seconds=.02
    bot={"id":"bot","name":"Fixture bot","model":None,"permission":"read_only","memoryOn":False,"intro":"Fixture","duty":"Synthetic inert fixture","paused":False,"failures":0}
    with store.transaction():
        bots.put("w","bot",bot)
        cid=store.create("w",kind="bot",bot_id="bot",line_id="bot")["id"]
        bots.write_routine("w",{"id":"routine","kind":"event","name":"Fixture event","active":True,"botId":"bot","conversationId":cid,
            "source":"fixture.events","params":{},"cursor":None,"nextDue":None,"instruction":"Synthetic inert receipt"})
    try:
        await worker.start()
        await eventually(lambda:len(streams.get("fixture.events",[]))==1)
        assert len(worker.listeners)==3 and len(worker.tasks)==1
        old_task=worker.tasks["w"];old_sub=worker.subs["w","routine"][1]
        first_stream=streams["fixture.events"][0]
        worker.ensure("w");worker.ensure("foreign")
        assert worker.tasks["w"] is old_task and "foreign" not in worker.tasks
        first_stream.push({"seq":1,"payload":"fixture only"},cursor="cursor-1")
        await eventually(lambda:len(admissions)==1)
        await eventually(lambda:store.db.execute("SELECT result FROM bot_wakes").fetchone()[0]=="failed")
        row=store.db.execute("SELECT cause,result,turn_id FROM bot_wakes").fetchone()
        cause=json.loads(row[0])
        assert row[1]=="failed" and row[2] is None and cause["events"][0]["seq"]==1
        assert bots.routine("w","routine")["cursor"]=="cursor-1"
        # Actual original listener reconnect after inert IPC failure; no
        # provider/socket is created by the stub.
        streams["platform.modules.changes"][0].fail(RuntimeError("synthetic IPC drop"))
        await eventually(lambda:len(streams["platform.modules.changes"])==2)
        assert streams["platform.modules.changes"][0].closed
        # Actual original workspace close cancels its runner and subscription.
        workspace_stream=streams["platform.workspace.changes"][0]
        workspace_stream.push({"kind":"closed","workspaceId":"w"})
        await eventually(lambda:"w" not in worker.tasks and first_stream.closed)
        assert not worker.signals and not worker.subs and old_task.done() and old_sub.done()
        workspace_stream.push({"kind":"opened","workspaceId":"w"})
        await eventually(lambda:len(streams.get("fixture.events",[]))==2)
        second_task=worker.tasks["w"];second_sub=worker.subs["w","routine"][1]
        assert second_task is not old_task and second_sub is not old_sub
        if enabled:
            assert not worker.runtime.retire_workspace("w",old_task)
            assert not worker.runtime.retire_subscription(("w","routine"),old_sub)
            assert worker.tasks["w"] is second_task and worker.subs["w","routine"][1] is second_sub
            loop=asyncio.get_running_loop()
            first=loop.call_later(100,lambda:None);second=loop.call_later(100,lambda:None)
            key=("w","fixture-timer")
            worker.coalesce_timers[key]=first
            first.cancel();worker.coalesce_timers[key]=second
            assert not worker.runtime.retire_timer(key,first)
            assert worker.coalesce_timers[key] is second
            assert worker.runtime.retire_timer(key,second)
            second.cancel()
        workspace_stream.push({"kind":"closed","workspaceId":"w"})
        await eventually(lambda:"w" not in worker.tasks and streams["fixture.events"][1].closed)
        assert not worker.signals and not worker.subs and not worker.sub_retry and not worker.coalesce_timers and not worker.event_coalesce_until
        assert not worker.consolidators and second_task.done() and second_sub.done()
        assert len(admissions)==1 and len(notices)==1 and not stops
        observed={"streamCalls":stream_calls,"activities":activities,"admissions":admissions,"notices":notices,
            "wake":(row[1],row[2],cause["kind"],cause["source"],cause["events"]),
            "cursor":bots.routine("w","routine")["cursor"],
            "listenerCount":len(worker.listeners),"allClosed":True}
        return observed
    finally:
        tasks=list(worker.tasks.values())+list(worker.listeners)
        for task in tasks:task.cancel()
        await asyncio.gather(*tasks,return_exceptions=True)
        assert all(stream.closed for values in streams.values() for stream in values)
        store.close()

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-bot-runtime-") as td:
        root=Path(td);a=await fixture(root/"old",False);b=await fixture(root/"native",True)
        assert a==b,(a,b)
        print("PASS actual original BotWorker start/run/listeners/reconnect/workspace close/reopen, one refusing synthetic event and no executed turn")
        print(json.dumps(b,ensure_ascii=False))
        print("PASS native exact current task/subscription/timer retirement, stale old handle refusal and zero orphan workspace resources; no external provider/tool/notification/network")
if __name__=="__main__":asyncio.run(main())

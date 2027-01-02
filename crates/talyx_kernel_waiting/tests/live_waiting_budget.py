"""Actual authenticated original waiting byte/cursor reservation lifecycle."""
from __future__ import annotations
import asyncio,ctypes,gc,json,os,signal,time,weakref,sys
from contextlib import AsyncExitStack
from unittest.mock import patch
import orjson
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_promotion import setup_fixture,start_late,queued
from live_module_read import PROVIDER,CONSUMER
from live_resources import rss
from tests.platform.harness import write_contract
M=1024*1024
def fixture():
    f,echo,late=setup_fixture(triple=True,recorded_waiting=True,module_read=True,outbound_budget=(48*M,M),
        receive_budget=(64*M,17*M+65536+8,M),batched_read_status=True,waiting_budget=(12*M,6*M,5*M))
    for m,base in (("echo",echo),("late",late)):
        p=base/"entry.py";p.write_text(p.read_text()+PROVIDER);write_contract(f.official/m)
    p=f.official/"consumer/backend/entry.py";p.write_text(p.read_text()+CONSUMER);write_contract(f.official/"consumer")
    return f,echo,late
def state(p,label):
    q=p.host.router.native_waiting;s=q.resource_snapshot()
    print("WAIT",label,json.dumps({"waiting":s,"host_memory":rss(),"outbound":q.runtime.budget_state()},sort_keys=True),flush=True)
    return s
def byid(q,rid):
    return next(r for r in q.records.values() if r.item.origin_id==rid)
def check(q,rid,body,cursor=None,present=False):
    row=byid(q,rid)
    assert row.charge==(len(json.dumps(body).encode()),len(orjson.dumps(cursor)) if present else 0,0),(rid,row.charge)
    return weakref.ref(row.item)
async def req(w,rid,n,size):
    body={"n":n,"text":"X"*size}
    await send(w,{"t":"call","id":rid,"cap":"late.native_read_fixture"},body)
    return body
async def subscribe(w,rid,n,size,cursor):
    body={"n":n,"text":"Y"*size}
    await send(w,{"t":"sub","id":rid,"sub":rid,"cap":"late.native_read_stream_fixture","cursor":cursor},body)
    return body
async def reject(w,rid):
    h,b=await recv(w,8)
    assert h["t"]=="error" and h["id"]==rid and h["err"]["code"]=="unavailable" and h["err"]["execution"]=="not_started" and h["err"]["effects"]=="none",h
    assert "waiting byte budget" in h["err"]["message"],h
async def pressure():
    f,echo,late=fixture()
    try:
        async with actual(f,True) as p:
            proc=await start_late(p);q=p.host.router.native_waiting;rt=q.runtime;lib=rt.lib
            async with AsyncExitStack() as stack:
                a,b,c,d=[await stack.enter_async_context(await authenticated(p)) for _ in range(4)]
                for w in (a,b,c,d):await recv(w)
                state(p,"idle")
                body=await req(a,"big-a",1,4*M);await queued(p,1)
                refa=check(q,"big-a",body);del body
                await req(a,"origin-full",2,3*M);await reject(a,"origin-full");assert len(q)==1
                await req(d,"ticket-full",3,6*M);await reject(d,"ticket-full");assert len(q)==1
                cur={"token":"C"*(M//2),"position":7}
                body=await subscribe(b,"sub-b",4,3*M,cur);await queued(p,2)
                refb=check(q,"sub-b",body,cur,True);del body
                body=await req(b,"keep-b",5,2*M);await queued(p,3);refkeep=check(q,"keep-b",body);del body
                modulecur={"token":"D"*(M//2),"position":8}
                await send(c,{"t":"call","id":"module-stream","cap":"consumer.native_module_stream_forward"},{"target":"late","n":6,"cursor":modulecur})
                await queued(p,4)
                mod=next(r for r in q.records.values() if getattr(r.item.origin,"module",None)=="consumer")
                assert mod.charge==(len(orjson.dumps({"n":6,"hold":False})),len(orjson.dumps(modulecur)),len(orjson.dumps(modulecur))),mod.charge
                refmod=weakref.ref(mod.item);del mod
                before=state(p,"pressure")
                assert 10*M<before["total"]<12*M
                await req(d,"aggregate-full",7,2*M);await reject(d,"aggregate-full")
                assert q.resource_snapshot()==before
                body=await req(d,"healthy-small",8,0);await queued(p,5);refd=check(q,"healthy-small",body)
                assert (await p.call("echo.whoami"))["pid"]==p.process("echo").endpoint.pid
                state(p,"small-admitted")
                await send(a,{"t":"cancel","id":"big-a"});await reply(a,"big-a","cancelled","not_started")
                await until(lambda:refa() is None);state(p,"cancel-refund")
                await send(b,{"t":"unsub","sub":"sub-b"});await reply(b,"sub-b","cancelled","not_started")
                await until(lambda:refb() is None);state(p,"unsub-refund")
                keyd=byid(q,"healthy-small").origin
                await d.close();await queued(p,2);await until(lambda:refd() is None)
                state(p,"origin-retired")
                # Exact old-generation scalar admission cannot resurrect it.
                row=byid(q,"keep-b")
                assert lib.talyx_runtime_waiting_budget_admit(rt.handle,999999,row.provider,keyd,row.request,1,row.deadline,1,0,0)==-1
                del row
                transfers=[]
                def prepare_wrapper(real):
                    def wrapped(*args):
                        ticket=args[1];prior=q.resource_snapshot();row=q.records[ticket];charge=sum(row.charge)
                        plan=real(*args)
                        if not plan:return plan
                        assert q.resource_snapshot()==prior
                        stage=rt.budget_state()["promotion"]
                        assert stage[1]>charge-row.charge[1]-row.charge[2]
                        transfers.append(["prepare",ticket,prior["total"],charge,stage[1]])
                        return plan
                    return wrapped
                def commit_wrapper(real):
                    def wrapped(handle,plan,now,out):
                        prior=q.resource_snapshot();stage=rt.budget_state()["promotion"];ticket=transfers[-1][1]
                        rc=real(handle,plan,now,out)
                        assert rc==1,rc
                        next_state=q.resource_snapshot([k for k in q.records if k!=ticket])
                        assert prior["total"]-next_state["total"]==transfers[-1][3]
                        assert rt.budget_state()["promotion"]==(0,0)
                        assert rt.budget_state()["owners"][stage[0]]>=stage[1]
                        transfers.append(["commit",ticket,next_state["total"],stage[1]])
                        return rc
                    return wrapped
                with patch.object(lib,"talyx_runtime_promote_send_prepare",prepare_wrapper(lib.talyx_runtime_promote_send_prepare)),patch.object(lib,"talyx_runtime_promote_read_prepare",prepare_wrapper(lib.talyx_runtime_promote_read_prepare)),patch.object(lib,"talyx_runtime_promote_send_commit",commit_wrapper(lib.talyx_runtime_promote_send_commit)),patch.object(lib,"talyx_runtime_promote_read_commit",commit_wrapper(lib.talyx_runtime_promote_read_commit)):
                    (late/"admit").touch();await p.ready("late")
                    assert await reply(b,"keep-b")=={"n":5,"length":2*M}
                    assert await reply(c,"module-stream")=={"items":[{"n":6,"step":1}]*2,"cursor":{"next":6}}
                assert len(transfers)==4,transfers
                assert q.resource_snapshot()["total"]==0
                await until(lambda:refkeep() is None and refmod() is None)
                assert (late/"read-order").read_text().splitlines()==["5"]
                assert json.loads((late/"stream-6").read_text())=={"cursor":modulecur,"origin":"module","module":"consumer"}
                assert not (late/"stream-4").exists()
                state(p,"promoted");print("TRANSFER",json.dumps(transfers),flush=True)
                await no_frame(a);await no_frame(b);await no_frame(c)
            assert not q.poisoned
        assert not rt.handle
        print("PASS actual waiting body/cursor byte pressure exact admission/refusal/refund, weak removed callbacks, small healthy, origin close/ABA and private-to-FIFO transfer",flush=True)
    finally:f.close()

async def count_expiry():
    f,echo,late=fixture()
    try:
        async with actual(f,True) as p:
            q=p.host.router.native_waiting;rt=q.runtime
            async with await authenticated(p) as w:
                await recv(w);await start_late(p);clock=time.monotonic()
                for i in range(1001):await req(w,f"count-{i}",100+i,0)
                await until(lambda:len(q)==1000,15)
                h,_=await recv(w,15)
                assert h["id"]=="count-1000" and h["err"]["execution"]=="not_started",h
                assert "too many calls" in h["err"]["message"],h
                count=state(p,"count-limit");assert len(count["rows"])==1000 and count["total"]<M
                ref=weakref.ref(byid(q,"count-0").item)
                await w.close();await until(lambda:len(q)==0,10);await until(lambda:ref() is None)
                print("PASS actual unchanged count1000/next rejected, disconnect resource zero",round(time.monotonic()-clock,3),"s",flush=True)
            async with await authenticated(p) as w:
                await recv(w);body=await req(w,"expire",80,2*M);await queued(p,1)
                ref=check(q,"expire",body);del body
                clock=time.monotonic();h,_=await recv(w,34)
                elapsed=time.monotonic()-clock
                assert h["id"]=="expire" and h["err"]["execution"]=="not_started" and 29<=elapsed<=32,(h,elapsed)
                await until(lambda:ref() is None);assert q.resource_snapshot()["total"]==0
                # Explicit original provider stop and fresh ready generation.
                body=await req(w,"old",81,2*M);await queued(p,1);ref=check(q,"old",body)
                old=p.process("late").endpoint.framing.registry_key
                await p.host.stop_module("late","reload");await reply(w,"old","unavailable","not_started")
                await until(lambda:ref() is None);assert q.resource_snapshot()["total"]==0
                await start_late(p);assert p.process("late").endpoint.framing.registry_key!=old
                body=await req(w,"fresh",82,0);await queued(p,1)
                (late/"admit").touch();await p.ready("late");assert await reply(w,"fresh")=={"n":82,"length":0}
                assert (late/"read-order").read_text().splitlines()==["82"]
                state(p,"fresh-after-expiry")
                print("PASS real unchanged 30s expiry, stop exact refund, new original provider only fresh dispatch",round(elapsed,3),"s",flush=True)
    finally:f.close()

async def malformed():
    f,echo,late=fixture()
    try:
        async with actual(f,True) as p:
            await start_late(p);q=p.host.router.native_waiting;rt=q.runtime;lib=rt.lib
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);await recv(b)
                body=await req(a,"old",1,2*M);await queued(p,1);ref=check(q,"old",body);del body
                actual_admit=lib.talyx_runtime_waiting_budget_admit;actual_snapshot=lib.talyx_runtime_waiting_budget_snapshot;arm=[];fired=[]
                def admit(*args):
                    status=actual_admit(*args)
                    if status==0:arm.append(args[1])
                    return status
                def snapshot(h,out,n):
                    rc=actual_snapshot(h,out,n)
                    if rc==0 and arm and not fired:
                        out[3]+=1;fired.append(arm.pop())
                    return rc
                with patch.object(lib,"talyx_runtime_waiting_budget_admit",admit),patch.object(lib,"talyx_runtime_waiting_budget_snapshot",snapshot):
                    await req(b,"corrupt",2,2*M)
                    await reply(a,"old","unavailable","not_started");await reply(b,"corrupt","unavailable","not_started")
                assert fired and q.poisoned and not q.records;await until(lambda:ref() is None)
                (late/"admit").touch();await p.ready("late")
                assert not (late/"read-order").exists()
                await req(b,"direct",3,0);assert await reply(b,"direct")=={"n":3,"length":0}
                assert (late/"read-order").read_text().splitlines()==["3"]
                await no_frame(a);await no_frame(b)
                print("PASS actual malformed post-admission resource receipt, waiting domains fenced and original unsent callbacks once, direct authorized work remains",flush=True)
    finally:f.close()
async def worker_loss():
    f,echo,late=fixture()
    # Disable the unrelated copied fixture startup late.ping so an actual
    # restarted consumer does not introduce an unrelated pending body here.
    # The original SDK process/auth and original module call remain real.
    entry=f.official/"consumer/backend/entry.py"
    entry.write_text(entry.read_text().replace(", asyncio.create_task(_call_late(ctx))",""))
    write_contract(f.official/"consumer")
    try:
        async with actual(f,True) as p:
            await start_late(p);q=p.host.router.native_waiting;rt=q.runtime
            proc=p.process("consumer");old=proc.process;key=proc.endpoint.framing.registry_key
            own=[identity(x) for x in ownership(p,"consumer",True)]
            async with await authenticated(p) as w:
                await recv(w)
                cursor={"token":"W"*(M//2)}
                await send(w,{"t":"call","id":"old","cap":"consumer.native_module_stream_forward"},{"target":"late","n":88,"cursor":cursor})
                await queued(p,1)
                row=next(iter(q.records.values()));assert row.origin==key and row.charge[1]==row.charge[2]==len(orjson.dumps(cursor))
                ref=weakref.ref(row.item);del row
                state(p,"module-before-loss")
                os.kill(proc.endpoint.pid,signal.SIGKILL)
                await reply(w,"old","provider_restarted","unknown")
                await queued(p,0);await until(lambda:ref() is None);state(p,"module-loss-refund")
                await until(lambda:p.process("consumer").process is not old and p.process("consumer").state=="ready",15)
                await gone(own)
                fresh=p.process("consumer").endpoint.framing.registry_key
                assert fresh!=key and key not in rt.sockets
                await send(w,{"t":"call","id":"new","cap":"consumer.native_module_stream_forward"},{"target":"late","n":89,"cursor":cursor})
                await queued(p,1)
                row=next(iter(q.records.values()));assert row.origin==fresh
                assert rt.lib.talyx_runtime_waiting_budget_admit(rt.handle,999999,row.provider,key,row.request,2,row.deadline,1,1,1)==-1
                del row
                (late/"admit").touch();await p.ready("late")
                assert await reply(w,"new")=={"items":[{"n":89,"step":1}]*2,"cursor":{"next":89}}
                assert not (late/"stream-88").exists() and (late/"stream-89").exists()
                assert q.resource_snapshot()["total"]==0
                await no_frame(w)
                print("PASS actual waiting module-origin SIGKILL refund, old origin key denied, fresh authentic cursor only, no replay",flush=True)
    finally:f.close()

async def recorded_regression():
    from live_framing import NativeWorkerFixture
    from live_recorded_waiting import case,pressure
    original=NativeWorkerFixture.__init__
    def selected(self,*args,**kwargs):
        if kwargs.get("unified"):kwargs["waiting_budget"]=(72*M,64*M,5*M)
        original(self,*args,**kwargs)
    with patch.object(NativeWorkerFixture,"__init__",selected):
        for mode in ("normal","pre-cancel","cancel","throw","after-throw","provider-close","preflight-cancel","lost-promote-ack","lost-send"):
            await case(mode)
        await pressure(True)
    print("PASS original recorded waiting promotion, CallLog and actual accepted partial worker kill under explicit waiting resource mode",flush=True)

async def main():
    if "--recorded" in sys.argv:await recorded_regression();return
    if "--loss" in sys.argv:await worker_loss();return
    if "--count" in sys.argv:await count_expiry();return
    if "--fault" in sys.argv:await malformed();return
    await pressure()
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
